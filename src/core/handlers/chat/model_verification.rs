use crate::{
	Error, Result,
	core::{
		handlers::{
			providers::keys as provider_keys, settings::instance_settings,
			usage as usage_accounting,
		},
		models::{
			auth::UserId,
			config::LocalModelsUrl,
			model_verification::{ModelVerification, VerificationStatus},
			providers::keys::ProviderId,
			settings::{AllowedModel, MAX_VERIFY_MODELS, ZeroRetention},
			usage::TaskType,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::providers::{self, ChatRequest, Provider, ProviderEvent},
};
use futures_util::StreamExt;
use std::sync::Arc;

/// Verifies each `model` on `provider` with one minimal chat request, using
/// the requester's own key and their zero-retention preference, so the result
/// matches what real traffic will get. Results are upserted and returned.
///
/// Requests run serially: a provider hiccup then delays the next test instead
/// of hammering the API concurrently.
pub async fn verify_models(
	db: Arc<Database>,
	user_id: UserId,
	provider: &ProviderId,
	models: Vec<AllowedModel>,
	local_models_url: Option<LocalModelsUrl>,
) -> Result<Vec<ModelVerification>> {
	let mut results = Vec::new();
	if models.is_empty() {
		return Ok(results);
	}
	if models.len() > MAX_VERIFY_MODELS {
		return Err(Error::Chat(format!(
			"at most {MAX_VERIFY_MODELS} models may be verified per request"
		)));
	}

	let zero_retention = instance_settings::provider_zero_retention(&db, provider)?;
	let api_key = provider_keys::load_key_or_empty(&db, user_id, provider)?;
	let registered =
		providers::RegisteredProvider::for_id(provider, &api_key, local_models_url.as_ref())?;

	for model in models {
		let (verification, usage) =
			verify_one(&registered, provider, model.clone(), zero_retention).await;
		tracing::debug!(
			"model verification {provider}/{}: {}",
			verification.model,
			verification.status.as_str()
		);

		db.execute(
			schemas::MODEL_VERIFICATIONS_UPSERT,
			vec![
				DbValue::Text(user_id.to_string()),
				DbValue::Text(provider.to_string()),
				DbValue::Text(verification.model.to_string()),
				DbValue::Text(verification.status.as_str().to_string()),
				DbValue::from_option_text(verification.detail.clone()),
				DbValue::Text(verification.verified_at.to_rfc3339()),
			],
		)?;
		if let Some(usage) = usage
			&& let Err(e) = usage_accounting::record_task_usage(
				&db,
				user_id,
				provider,
				&model,
				TaskType::Verification,
				&usage,
			) {
			tracing::warn!("record verification usage ({provider}): {e}");
		}
		results.push(verification);
	}

	Ok(results)
}

/// Stored results for a provider, as last verified.
pub fn list_verifications(
	db: &Database,
	user_id: UserId,
	provider: &ProviderId,
) -> Result<Vec<ModelVerification>> {
	db.get_records(
		schemas::MODEL_VERIFICATIONS_LIST_BY_PROVIDER,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(provider.to_string())],
	)
}

/// One test request: a tiny user message, no tools, no effort override. The
/// stream is read until its terminal event. Returns the verification plus
/// the usage the provider reported, for the usage ledger.
async fn verify_one(
	registered: &providers::RegisteredProvider,
	provider: &ProviderId,
	model: AllowedModel,
	zero_retention: ZeroRetention,
) -> (ModelVerification, Option<providers::Usage>) {
	let request = ChatRequest {
		model: model.to_string(),
		messages: vec![verify_message()],
		tools: Vec::new(),
		effort: None,
		zero_retention,
		session_id: None,
	};

	let mut stream = match registered.stream_chat(request).await {
		Ok(stream) => stream,
		Err(e) => {
			return (
				ModelVerification::new(
					provider,
					model,
					VerificationStatus::Error,
					Some(e.to_string()),
				),
				None,
			);
		},
	};

	while let Some(event) = stream.next().await {
		match event {
			ProviderEvent::Done {
				usage,
				..
			} => {
				return (
					ModelVerification::new(provider, model, VerificationStatus::Ok, None),
					usage,
				);
			},
			ProviderEvent::Error(message) => {
				let status = if is_zdr_rejection(&message) {
					VerificationStatus::ZdrUnsupported
				} else {
					VerificationStatus::Error
				};
				let detail = (status == VerificationStatus::Error).then_some(message);
				return (ModelVerification::new(provider, model, status, detail), None);
			},
			ProviderEvent::Delta(_)
			| ProviderEvent::ReasoningDelta(_)
			| ProviderEvent::ToolDelta(_) => {},
		}
	}

	// Stream ended without a terminal event: treat as a transport failure.
	(
		ModelVerification::new(
			provider,
			model,
			VerificationStatus::Error,
			Some("provider stream ended without a result".to_string()),
		),
		None,
	)
}

/// The single user message every verification request sends.
fn verify_message() -> providers::ChatMessage {
	providers::ChatMessage::user("Reply with the single word: OK")
}

/// A zero-data-retention rejection, recognized by its wording. Deliberately
/// raw: the provider error is wire output with no structured kind, so the
/// classification can only match on the text until the provider boundary
/// carries a typed error.
fn is_zdr_rejection(message: &str) -> bool {
	message.to_lowercase().contains("data policy")
}
