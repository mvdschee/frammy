use crate::{
	Error, Result,
	core::{
		handlers::{
			chat::diff::{DiffRow, line_diff},
			memory::memories,
			providers::keys as provider_keys,
			settings::{instance_settings, user_settings as user_settings_core},
			usage as usage_accounting,
		},
		models::{
			auth::UserId,
			config::{DataDir, LocalModelsUrl},
			providers::keys::ProviderId,
			settings::AllowedModel,
			usage::TaskType,
			user_settings::{SystemInstruction, UserSettings},
		},
		prompts,
	},
	repository::db::Database,
	services::providers::{self, Provider, ProviderEvent},
};
use futures_util::StreamExt;

/// The gather result: the model's proposed instruction plus its line diff
/// against the currently stored one, ready for the review UI.
#[derive(Debug, Clone, serde::Serialize)]
pub struct GatherResponse {
	pub proposal: String,
	pub rows: Vec<DiffRow>,
}

/// The review's outcome: the composed instruction to store.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ApplyPayload {
	/// The instruction as composed from accepted lines; blank clears it.
	pub instruction: String,
}

/// Asks the model to revise the user's instruction from their memory files
/// and returns the proposal as a line diff against the stored instruction.
pub async fn gather_instruction(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	local_models_url: Option<LocalModelsUrl>,
) -> Result<GatherResponse> {
	let settings = user_settings_core::get_user_settings(db, user_id)?;
	let current = settings.system_instruction.map(|s| s.to_string()).unwrap_or_default();

	let memories_text = memories_block(data_dir, user_id)?;
	let proposal = run_gather(db, user_id, &current, &memories_text, local_models_url).await?;

	Ok(GatherResponse {
		rows: line_diff(&current, &proposal),
		proposal,
	})
}

/// Builds the memory block the gather request carries: every memory file's
/// content under its path, frontmatter stripped, the whole tree uncapped
/// (its size is bounded at write time). These files are the user's durable
/// knowledge — the agent's memory of them.
fn memories_block(data_dir: &DataDir, user_id: UserId) -> Result<String> {
	let root = memories::memories_dir(data_dir, user_id)?;
	let block = memories::content_block(&root)?;
	Ok(if block.is_empty() {
		"(no memories yet)".to_string()
	} else {
		block
	})
}

/// One small request (collected from the stream) asking for the revised
/// instruction. Model choice mirrors title generation: the compacting model
/// of the default provider, falling back to the default model itself.
async fn run_gather(
	db: &Database,
	user_id: UserId,
	current: &str,
	memories_text: &str,
	local_models_url: Option<LocalModelsUrl>,
) -> Result<String> {
	let (provider_id, model) = resolve_model(db, user_id)?;
	let api_key = provider_keys::load_key_or_empty(db, user_id, &provider_id)?;
	let provider =
		providers::RegisteredProvider::for_id(&provider_id, &api_key, local_models_url.as_ref())?;

	let request = providers::ChatRequest {
		model: model.to_string(),
		messages: vec![
			providers::ChatMessage::system(prompts::INSTRUCTION_GATHER),
			providers::ChatMessage::user(format!(
				"## Current instruction\n\n{}\n\n## User memories\n\n{memories_text}",
				if current.trim().is_empty() {
					"(none yet)"
				} else {
					current.trim()
				}
			)),
		],
		tools: Vec::new(),
		effort: None,
		zero_retention: instance_settings::provider_zero_retention(db, &provider_id)?,
		session_id: None,
	};

	let mut stream = provider.stream_chat(request).await?;
	let mut text = String::new();
	while let Some(event) = stream.next().await {
		match event {
			ProviderEvent::Delta(delta) => text.push_str(&delta),
			ProviderEvent::Done {
				usage,
				..
			} => {
				if let Some(usage) = usage
					&& let Err(e) = usage_accounting::record_task_usage(
						db,
						user_id,
						&provider_id,
						&model,
						TaskType::Instruction,
						&usage,
					) {
					tracing::warn!("record gather usage: {e}");
				}
				break;
			},
			ProviderEvent::Error(message) => return Err(Error::Chat(message)),
			_ => {},
		}
	}

	let proposal = sanitize_proposal(&text);
	if proposal.is_empty() {
		return Err(Error::Chat("the model returned an empty instruction".to_string()));
	}
	Ok(proposal)
}

/// The provider and model for the gather call: the user's default model's
/// provider, or the instance default when the user has not picked one, and
/// that provider's task model (cheap) when configured, else the default
/// model itself. The account's run-tasks-locally setting overrides both
/// (`resolve_task_model`). Shared with the background memory extraction
/// job, which has no conversation to take its provider from.
pub(crate) fn resolve_model(db: &Database, user_id: UserId) -> Result<(ProviderId, AllowedModel)> {
	let default = user_settings_core::get_user_settings(db, user_id)?
		.default_model
		.or(instance_settings::get_settings(db)?.default_model)
		.ok_or_else(|| {
			Error::Chat(
				"pick a default model in the settings before gathering preferences".to_string(),
			)
		})?;
	instance_settings::resolve_task_model(db, user_id, &default.provider, default.model)
}

/// Strips a wrapping code fence the model may add despite the prompt, plus
/// surrounding whitespace.
fn sanitize_proposal(raw: &str) -> String {
	let mut text = raw.trim();
	if let Some(rest) = text.strip_prefix("```") {
		text = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
		if let Some(body) = text.strip_suffix("```") {
			text = body;
		}
	}
	text.trim().to_string()
}

/// Stores the composed instruction. Returns the updated settings document.
pub fn apply_instruction(
	db: &Database,
	user_id: UserId,
	payload: ApplyPayload,
) -> Result<UserSettings> {
	let instruction = payload.instruction.trim();

	let mut settings = user_settings_core::get_user_settings(db, user_id)?;
	settings.system_instruction = if instruction.is_empty() {
		None
	} else {
		// the cap lives in the type: an over-length instruction cannot exist
		Some(SystemInstruction::try_new(instruction)?)
	};
	user_settings_core::update_user_settings(db, user_id, &settings)?;
	Ok(settings)
}
