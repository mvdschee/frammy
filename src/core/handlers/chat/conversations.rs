use super::stream_hub::{
	HubStream, REPLY_LOOP_AND_TITLE_FINISHERS, REPLY_LOOP_FINISHERS, StreamRegistry,
};
use crate::{
	Error, ProviderError, Result,
	core::{
		handlers::{
			artifact::artifacts as artifact_handlers,
			auth::redacted_email,
			chat::{
				attachments,
				chat_tools::{self, MAX_TOOL_ROUNDS},
				compaction::{
					EST_CHARS_PER_TOKEN, get_compacted_history, hard_cap_check, note_return,
				},
				groups as group_handlers,
			},
			filesystem::{self},
			memory::memories,
			project::projects as project_handlers,
			providers::keys as provider_keys,
			purge::enqueue_purge_job,
			settings::{instance_settings, user_settings as user_settings_core},
			storage::{Quota, StorageGuard, UserStorage},
			usage as usage_accounting,
		},
		models::{
			TITLE_MAX_CHARS,
			artifact::artifacts::{
				ArtifactId, LinkedArtifact, MAX_LINKED_INJECTED, MintedPreviewToken, PreviewToken,
				VerifiedPreviewToken,
			},
			auth::{Caller, JwtId, JwtSecret, SessionVersion, UnixSeconds, User, UserId},
			chat::{
				compaction::EstimatedTokens,
				conversations::{
					AttachmentId, AttachmentInput, ChatMessageId, ChatRole, Container,
					Conversation, ConversationId, CreateConversationPayload, MAX_ATTACHMENTS,
					MAX_BULK_CONVERSATIONS, Message, MessageAttachment, Private,
					SendMessagePayload, ServeMediaType, StoredBytes, Title, ToolCallId,
					TrashedConversation, UpdateConversationPayload,
				},
			},
			config::{DataDir, LocalModelsUrl, StorageLimits},
			filesystem::{ConversationPath, RelativePath, SafePath, ToolWorkspace},
			lifecycle::{PurgeGeneration, PurgeTarget},
			settings::ZeroRetention,
			usage::TaskType,
		},
		prompts,
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::{
		image_processing,
		providers::{
			self, ChatContent, ChatMessage, ChatPart, ChatRequest, FinishReason, Provider,
			ProviderEvent, ToolCall, ToolDef, Usage,
		},
		search::RegisteredSearchProvider,
	},
	utils::json_error_location,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};
use tokio::{spawn, task::spawn_blocking};

/// One event of the reply stream: whatever the provider emits, plus the
/// title this handler generates.
#[derive(Debug, Clone, PartialEq)]
pub enum ReplyEvent {
	Provider(ProviderEvent),
	Title(String),
	/// The subscriber fell too far behind the run's buffer; the stream ends
	/// and the client falls back to the persisted history.
	Reset,
	/// A terminal failure of the run: a typed provider failure or an
	/// app-owned local failure. The SSE wire exposes only the stable code and
	/// generic message.
	Failed(ReplyError),
}

/// A run-ending failure. Provider failures carry their typed class; the local
/// variants are app-owned conditions. The wire carries only [`Self::code`]
/// and [`Self::message`], never upstream text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyError {
	Provider(ProviderError),
	WorkspaceUnavailable,
	ToolRoundLimit,
	Internal,
}

impl ReplyError {
	pub const fn code(self) -> &'static str {
		match self {
			Self::Provider(error) => error.code(),
			Self::WorkspaceUnavailable => "workspace_unavailable",
			Self::ToolRoundLimit => "tool_round_limit",
			Self::Internal => "stream_failed",
		}
	}

	pub const fn message(self) -> &'static str {
		match self {
			Self::Provider(error) => error.client_message(),
			Self::WorkspaceUnavailable => "workspace could not be prepared",
			Self::ToolRoundLimit => {
				"the model kept requesting tools and the round limit was reached"
			},
			Self::Internal => "the reply stream failed",
		}
	}

	fn from_error(error: Error) -> Self {
		match error {
			Error::Provider(error) => Self::Provider(error),
			_ => Self::Internal,
		}
	}
}

// --- Conversation CRUD ---

pub fn create_conversation(
	db: &Database,
	user_id: UserId,
	payload: CreateConversationPayload,
) -> Result<Conversation> {
	instance_settings::ensure_provider_allowed(db, &payload.provider, &payload.model)?;
	validate_optional_artifact(db, user_id, payload.artifact_id)?;
	let container = payload.container.unwrap_or(Container::Unfiled);
	validate_container(db, user_id, container)?;

	let conversation = Conversation::try_new(
		user_id,
		payload.title,
		payload.provider,
		payload.model,
		payload.effort,
		payload.artifact_id,
		container,
		payload.private.unwrap_or(Private::new(false)),
	)?;

	let inserted = db.execute(
		schemas::CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.user_id.to_string()),
			DbValue::Text(conversation.title.clone().map(|t| t.to_string()).unwrap_or_default()),
			DbValue::Text(conversation.provider.to_string()),
			DbValue::Text(conversation.model.to_string()),
			DbValue::from_option_text(conversation.effort.map(|e| e.as_str().to_string())),
			DbValue::from_option_text(conversation.artifact_id.map(|id| id.to_string())),
			DbValue::from_option_text(conversation.container.group().map(|id| id.to_string())),
			DbValue::from_option_text(conversation.container.project().map(|id| id.to_string())),
			DbValue::Integer(conversation.private.value() as i64),
			DbValue::Text(conversation.created_at.to_rfc3339()),
			DbValue::Text(conversation.updated_at.to_rfc3339()),
		],
	)?;
	if inserted != 1 {
		return Err(Error::NotFound("conversation relationship not found".to_string()));
	}
	Ok(conversation)
}

pub fn list_conversations(db: &Database, user_id: UserId) -> Result<Vec<Conversation>> {
	db.get_records(schemas::CONVERSATIONS_LIST_BY_USER, vec![DbValue::Text(user_id.to_string())])
}

/// The account's soft-deleted conversations, newest deletion first, for the
/// settings' "recently deleted" section.
pub fn list_trashed(db: &Database, user_id: UserId) -> Result<Vec<TrashedConversation>> {
	db.get_records(
		schemas::CONVERSATIONS_LIST_TRASHED_BY_USER,
		vec![DbValue::Text(user_id.to_string())],
	)
}

/// Loads a conversation with the ownership check: another user's conversation
/// reads as not found (no existence leak).
pub(crate) fn load_owned_conversation(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<Conversation> {
	let conversation: Option<Conversation> = db.get_record(
		schemas::CONVERSATIONS_FIND_BY_ID,
		vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;

	conversation.ok_or_else(|| Error::NotFound("conversation not found".to_string()))
}

pub fn get_messages(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<Vec<Message>> {
	load_owned_conversation(db, user_id, conversation_id)?;

	let mut messages: Vec<Message> = db.get_records(
		schemas::MESSAGES_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;
	attach_rows(db, user_id, conversation_id, &mut messages)?;
	Ok(messages)
}

pub fn update_conversation(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
	payload: UpdateConversationPayload,
) -> Result<Conversation> {
	let mut conversation = load_owned_conversation(db, user_id, conversation_id)?;

	// absent or null = unchanged, "" = clear, a value = set (payload fields
	// carry Option<Option<Title>> / Option<Option<Effort>>)
	if let Some(title) = payload.title {
		conversation.title = title;
	}
	if let Some(provider) = payload.provider {
		conversation.provider = provider;
	}
	if let Some(model) = payload.model {
		conversation.model = model;
	}
	// The stored pair is validated on every update: disabled or cleared
	// provider settings fail closed here too, not only at create/send.
	instance_settings::ensure_provider_allowed(db, &conversation.provider, &conversation.model)?;
	if let Some(effort) = payload.effort {
		conversation.effort = effort;
	}
	if let Some(artifact_id) = payload.artifact_id {
		validate_optional_artifact(db, user_id, artifact_id)?;
		conversation.artifact_id = artifact_id;
	}
	// The container slot is a single tagged value: absent = unchanged, any
	// present value replaces the whole filing (group, project or unfiled).
	if let Some(container) = payload.container {
		validate_container(db, user_id, container)?;
		conversation.container = container;
	}
	conversation.updated_at = Utc::now();

	let updated = db.execute(
		schemas::CONVERSATIONS_UPDATE_SETTINGS,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.title.clone().map(|t| t.to_string()).unwrap_or_default()),
			DbValue::Text(conversation.provider.to_string()),
			DbValue::Text(conversation.model.to_string()),
			DbValue::from_option_text(conversation.effort.map(|e| e.as_str().to_string())),
			DbValue::from_option_text(conversation.artifact_id.map(|id| id.to_string())),
			DbValue::from_option_text(conversation.container.group().map(|id| id.to_string())),
			DbValue::from_option_text(conversation.container.project().map(|id| id.to_string())),
			DbValue::Integer(conversation.private.value() as i64),
			DbValue::Text(conversation.updated_at.to_rfc3339()),
			DbValue::Text(user_id.to_string()),
		],
	)?;
	if updated != 1 {
		return Err(Error::NotFound("conversation not found".to_string()));
	}
	Ok(conversation)
}

/// A group or project container may only point at the caller's own group or
/// project; `Unfiled` is always valid. Another user's or unknown container
/// reads as not found.
fn validate_container(db: &Database, user_id: UserId, container: Container) -> Result<()> {
	match container {
		Container::Group(group_id) => {
			group_handlers::load_owned_group(db, user_id, group_id).map(|_| ())
		},
		Container::Project(project_id) => {
			project_handlers::load_owned_project(db, user_id, project_id).map(|_| ())
		},
		Container::Unfiled => Ok(()),
	}
}

/// An artifact link may only point at the caller's live artifact; `None`
/// (no artifact) is always valid. Another user's or soft-deleted artifact
/// reads as not found, so the link cannot reference it.
fn validate_optional_artifact(
	db: &Database,
	user_id: UserId,
	artifact_id: Option<ArtifactId>,
) -> Result<()> {
	match artifact_id {
		Some(id) => artifact_handlers::load_owned_artifact(db, user_id, id).map(|_| ()),
		None => Ok(()),
	}
}

/// Soft deletes one conversation and enqueues its durable purge job in the
/// same transaction: the row and its messages stay until the purge grace
/// period (the 15-second undo window's server-side safety margin). Not owned,
/// unknown or already deleted reads as not found.
pub fn delete_conversation(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<()> {
	load_owned_conversation(db, user_id, conversation_id)?;
	let now = Utc::now();
	db.with_immediate_transaction(|tx| {
		let deleted = tx.execute(
			schemas::CONVERSATIONS_SOFT_DELETE,
			params_from_iter(vec![
				DbValue::Text(conversation_id.to_string()),
				DbValue::Text(now.to_rfc3339()),
				DbValue::Text(user_id.to_string()),
			]),
		)?;
		if deleted != 1 {
			return Err(Error::NotFound("conversation not found".to_string()));
		}
		enqueue_purge_job(
			tx,
			PurgeTarget::Conversation(conversation_id),
			user_id,
			PurgeGeneration::new(),
			now,
		)
	})
}

/// Soft deletes a batch in one UPDATE and enqueues a purge job for every row
/// newly deleted in the same transaction; ids not owned by the caller or
/// already deleted are silently not matched (the affected count reflects only
/// their own newly deleted rows).
pub fn delete_conversations_bulk(
	db: &Database,
	user_id: UserId,
	conversation_ids: &[ConversationId],
) -> Result<usize> {
	if conversation_ids.is_empty() {
		return Ok(0);
	}
	if conversation_ids.len() > MAX_BULK_CONVERSATIONS {
		return Err(Error::Chat(format!(
			"at most {MAX_BULK_CONVERSATIONS} conversations per request"
		)));
	}
	let now = Utc::now().to_rfc3339();
	db.with_immediate_transaction(|tx| {
		let sql = schemas::conversations_bulk_sql(
			schemas::CONVERSATIONS_BULK_SOFT_DELETE_PREFIX,
			schemas::BULK_SOFT_DELETE_FIRST_ID,
			conversation_ids.len(),
		);
		let deleted = tx.execute(
			&sql,
			params_from_iter(
				std::iter::once(DbValue::Text(user_id.to_string()))
					.chain(std::iter::once(DbValue::Text(now.clone())))
					.chain(conversation_ids.iter().map(|id| DbValue::Text(id.to_string())))
					.collect::<Vec<_>>(),
			),
		)?;
		for id in conversation_ids {
			tx.execute(
				schemas::PURGE_JOB_ENQUEUE_CONVERSATION_DELETED_AT,
				params_from_iter(vec![
					DbValue::Text(id.to_string()),
					DbValue::Text(user_id.to_string()),
					DbValue::Text(PurgeGeneration::new().to_string()),
					DbValue::Text(now.clone()),
				]),
			)?;
		}
		Ok(deleted)
	})
}

/// Undoes a batch soft delete and cancels each restored conversation's
/// pending purge job in the same transaction; ids the caller does not own, or
/// whose purge already claimed into `purging`, are not matched.
pub fn restore_conversations_bulk(
	db: &Database,
	user_id: UserId,
	conversation_ids: &[ConversationId],
) -> Result<usize> {
	if conversation_ids.is_empty() {
		return Ok(0);
	}
	if conversation_ids.len() > MAX_BULK_CONVERSATIONS {
		return Err(Error::Chat(format!(
			"at most {MAX_BULK_CONVERSATIONS} conversations per request"
		)));
	}
	let now = Utc::now().to_rfc3339();
	db.with_immediate_transaction(|tx| {
		let prefix = schemas::conversations_bulk_sql(
			schemas::CONVERSATIONS_BULK_RESTORE_PREFIX,
			schemas::BULK_RESTORE_FIRST_ID,
			conversation_ids.len(),
		);
		let sql = format!("{prefix}{}", schemas::CONVERSATIONS_RESTORE_REFUSE_PURGING);
		let restored = tx.execute(
			&sql,
			params_from_iter(
				std::iter::once(DbValue::Text(user_id.to_string()))
					.chain(conversation_ids.iter().map(|id| DbValue::Text(id.to_string())))
					.collect::<Vec<_>>(),
			),
		)?;
		for id in conversation_ids {
			tx.execute(
				schemas::PURGE_JOB_CANCEL_CONVERSATION_RESTORED,
				params_from_iter(vec![
					DbValue::Text(id.to_string()),
					DbValue::Text(user_id.to_string()),
					DbValue::Text(now.clone()),
				]),
			)?;
		}
		Ok(restored)
	})
}

/// Removes one conversation's on-disk workspace (tool files, attachments and
/// pending uploads) during purge. A missing directory is already the goal;
/// the removal runs under the account's storage lock.
pub(crate) fn remove_workspace(
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<()> {
	let workspace = workspace_dir(data_dir, user_id, conversation_id)?;
	let storage = UserStorage::for_user(data_dir, user_id, limits)?;
	let relative = storage.relative_to(workspace.as_ref())?;
	storage.with_lock(|guard| guard.delete_dir_tree(&relative))
}

// --- Message storage helpers ---

fn insert_message_tx(tx: &Connection, user_id: UserId, message: &Message) -> Result<()> {
	let inserted = tx.execute(
		schemas::MESSAGES_INSERT,
		params_from_iter(vec![
			DbValue::Text(message.id.to_string()),
			DbValue::Text(message.conversation_id.to_string()),
			DbValue::Text(message.role.as_str().to_string()),
			DbValue::Text(message.content.clone()),
			DbValue::Text(message.reasoning.clone()),
			DbValue::from_option_text(message.tool_call_id.clone().map(|id| id.to_string())),
			DbValue::from_option_text(message.tool_calls_json.clone()),
			DbValue::Text(message.created_at.to_rfc3339()),
			DbValue::from_option_integer(message.prompt_tokens.map(|v| v.value() as i64)),
			DbValue::from_option_integer(message.completion_tokens.map(|v| v.value() as i64)),
			DbValue::from_option_integer(message.cached_tokens.map(|v| v.value() as i64)),
			DbValue::from_option_real(message.cost_usd.map(|cost| cost.value())),
			DbValue::Text(user_id.to_string()),
		]),
	)?;
	if inserted != 1 {
		return Err(Error::NotFound("conversation not found".to_string()));
	}
	let touched = tx.execute(
		schemas::CONVERSATIONS_TOUCH,
		params_from_iter(vec![
			DbValue::Text(message.conversation_id.to_string()),
			DbValue::Text(Utc::now().to_rfc3339()),
			DbValue::Text(user_id.to_string()),
		]),
	)?;
	if touched != 1 {
		return Err(Error::NotFound("conversation not found".to_string()));
	}
	Ok(())
}

fn insert_message(db: &Database, user_id: UserId, message: &Message) -> Result<()> {
	db.with_immediate_transaction(|tx| insert_message_tx(tx, user_id, message))
}

/// Links the payload's uploaded files to the just-inserted message: validates
/// the attachment count and pending files, finalizes their stored names under
/// the account storage lock, then inserts the user message, attachment rows
/// and conversation touch in one transaction. A failed transaction reverts
/// the finalized names back to pending so the upload can be retried.
fn insert_user_message_with_attachments(
	db: &Database,
	storage: &UserStorage,
	limits: &StorageLimits,
	user_id: UserId,
	message: &Message,
	inputs: Option<Vec<AttachmentInput>>,
) -> Result<()> {
	let inputs = inputs.unwrap_or_default();
	if inputs.len() > MAX_ATTACHMENTS {
		return Err(Error::Chat(format!("at most {MAX_ATTACHMENTS} attachments per message")));
	}
	let mut seen = std::collections::HashSet::new();
	for input in &inputs {
		if !seen.insert(input.id) {
			return Err(Error::Chat(format!("attachment {} is listed twice", input.id)));
		}
	}
	if inputs.is_empty() {
		return db.with_immediate_transaction(|tx| insert_message_tx(tx, user_id, message));
	}

	storage.with_lock(|guard| {
		let revert =
			|guard: &mut StorageGuard,
			 finalized: &[(&AttachmentInput, StoredBytes, ServeMediaType)]| {
				for (input, _, media_type) in finalized {
					let pending = attachments::pending_relative(message.conversation_id, input.id);
					let finalized_path = attachments::attachment_relative(
						message.conversation_id,
						input.id,
						*media_type,
					);
					if let (Ok(pending), Ok(finalized_path)) = (pending, finalized_path) {
						let _ = guard.move_file(&finalized_path, &pending);
					}
				}
			};

		let mut finalized = Vec::with_capacity(inputs.len());
		for input in &inputs {
			match attachments::finalize_pending_in(
				guard,
				limits,
				message.conversation_id,
				input.id,
				input.file_name.as_ref(),
			) {
				Ok((size, media_type)) => finalized.push((input, size, media_type)),
				Err(e) => {
					revert(guard, &finalized);
					return Err(match e {
						Error::NotFound(_) => {
							// a missing file means the client sent a fabricated or stale id
							Error::Chat(format!("attachment {} is not uploaded", input.id))
						},
						other => other,
					});
				},
			}
		}

		let inserted = db.with_immediate_transaction(|tx| -> Result<()> {
			insert_message_tx(tx, user_id, message)?;
			for (input, size, media_type) in &finalized {
				let linked = tx.execute(
					schemas::ATTACHMENTS_INSERT,
					params_from_iter(vec![
						DbValue::Text(message.id.to_string()),
						DbValue::Text(input.id.to_string()),
						DbValue::Text(user_id.to_string()),
						DbValue::Text(message.conversation_id.to_string()),
						DbValue::Integer(size.value() as i64),
						DbValue::Text(message.created_at.to_rfc3339()),
						DbValue::Text(media_type.as_str().to_string()),
						DbValue::Text(
							input
								.file_name
								.as_ref()
								.map(|n| n.as_str().to_string())
								.unwrap_or_default(),
						),
					]),
				)?;
				if linked != 1 {
					return Err(Error::NotFound("attachment could not be linked".to_string()));
				}
			}
			Ok(())
		});

		if inserted.is_err() {
			revert(guard, &finalized);
		}
		inserted
	})
}

/// Storage row → provider-facing message. Tool calls stay the raw JSON string
/// the model produced. Only the current user message inlines image bytes,
/// within the inline-image budget; older user messages become bounded
/// metadata/text references and never read attachment files from disk.
pub fn to_chat_message(
	m: &Message,
	data_dir: &DataDir,
	user_id: UserId,
	inline_images: bool,
) -> Result<ChatMessage> {
	let tool_calls = match m.tool_calls_json.as_deref() {
		None => Vec::new(),
		Some(json) => serde_json::from_str::<Vec<ToolCall>>(json).map_err(|e| {
			Error::Database(format!(
				"corrupt tool_calls_json in message {} at {}",
				m.id,
				json_error_location(&e)
			))
		})?,
	};

	let content = if m.role == ChatRole::User && !m.attachments.is_empty() {
		ChatContent::Multimodal(user_multimodal_parts(m, data_dir, inline_images)?)
	} else {
		ChatContent::Text(m.content.clone())
	};

	Ok(ChatMessage {
		role: m.role.into(),
		content,
		tool_call_id: m.tool_call_id.clone().map(|id| id.to_string()),
		tool_calls,
	})
}

/// Text part first, then one part per attachment. The current message reads
/// current file attachments with bounded text prompts and inlines images only
/// while the per-image and aggregate budgets allow; older messages contribute
/// metadata references only, with no disk read.
fn user_multimodal_parts(
	m: &Message,
	data_dir: &DataDir,
	inline_images: bool,
) -> Result<Vec<ChatPart>> {
	let mut parts = vec![ChatPart::Text(m.content.clone())];
	if !inline_images {
		for attachment in &m.attachments {
			// Images are loadable on demand via `view_image` — the note
			// must say that, or the model reads it as "you can never see
			// this" and refuses even after it has loaded the image.
			let reason = match attachment.media_type.image_type() {
				Some(_) => format!(
					"contents are not inlined in history; call view_image with the path \
					 \"attachments/{}.{}\" to see it",
					attachment.id,
					attachment.media_type.ext()
				),
				None => "contents are not inlined in history".to_string(),
			};
			parts.push(ChatPart::Text(attachments::attachment_reference(attachment, &reason)));
		}
		return Ok(parts);
	}

	let mut budget = attachments::InlineImageBudget::new();
	for attachment in &m.attachments {
		if let Some(image) = attachment.media_type.image_type() {
			let loaded = attachments::read_stored_if_fits(data_dir, attachment, budget.allowance())
				.map_err(|e| Error::Database(format!("load attachment {}: {e}", attachment.id)))?;
			match loaded {
				Some(content)
					if budget.try_reserve(StoredBytes::new(content.bytes.len() as u64)) =>
				{
					parts.push(ChatPart::Image {
						media_type: image,
						data: BASE64.encode(&content.bytes),
					});
				},
				_ => parts.push(ChatPart::Text(attachments::attachment_reference(
					attachment,
					"image omitted: over the inline image budget",
				))),
			}
		} else {
			let text = attachments::file_prompt(data_dir, attachment)
				.map_err(|e| Error::Database(format!("load attachment {}: {e}", attachment.id)))?;
			parts.push(ChatPart::Text(text));
		}
	}

	Ok(parts)
}

/// Fills `Message.attachments` in from the message_attachments table through
/// the caller's owned, live conversation; row decoding starts every message
/// with an empty list.
pub(crate) fn attach_rows(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
	messages: &mut [Message],
) -> Result<()> {
	let rows: Vec<MessageAttachment> = db.get_records(
		schemas::ATTACHMENTS_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;
	let mut by_message: HashMap<ChatMessageId, Vec<MessageAttachment>> = HashMap::new();
	for row in rows {
		by_message.entry(row.message_id).or_default().push(row);
	}
	for message in messages {
		message.attachments = by_message.remove(&message.id).unwrap_or_default();
	}
	Ok(())
}

// --- Message send + tool-call loop ---

/// Everything the spawned reply and title tasks need about one send.
#[derive(Clone)]
struct ReplyContext {
	db: Arc<Database>,
	user_id: UserId,
	/// Redacted identity (`ma***@***le.org`) for log lines, so a run is
	/// attributable without the log carrying the full address or content.
	actor: String,
	conversation: Conversation,
	zero_retention: ZeroRetention,
	/// Config value the `local` provider streams from, threaded through from
	/// the web state so the provider itself stays config-free.
	local_models_url: Option<LocalModelsUrl>,
	/// Boot-time storage limits, threaded through from the web state so file
	/// writes and attachment finalization enforce the operator's quotas.
	limits: StorageLimits,
	/// The conversation artifact's outgoing links, resolved once with the
	/// system prompt so the injected index and the `read_linked_artifact`
	/// tool always agree.
	linked_artifacts: Vec<LinkedArtifact>,
}

// --- Linked-artifact injection ---

/// Most file entries one injected link block carries (names/paths only).
const LINKED_ARTIFACTS_MAX_ENTRIES: usize = 200;
/// Largest injected linked-artifacts section, in characters.
const LINKED_ARTIFACTS_MAX_CHARS: usize = 32 * 1024;

/// Builds the injected `## Linked artifacts` section for an artifact chat:
/// one block per outgoing link (title, kind and a names-only file index),
/// capped. Empty string when the artifact has no live outgoing links, or
/// when the chat has no artifact at all. File contents are never inlined;
/// the model reads on demand through `read_linked_artifact`.
fn linked_artifacts_section(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<String> {
	let linked = artifact_handlers::resolve_linked_artifacts(db, data_dir, user_id, artifact_id)?;
	if linked.is_empty() {
		return Ok(String::new());
	}

	let mut section = String::from("## Linked artifacts\n\n");
	section.push_str(prompts::LINKED_ARTIFACTS_PREAMBLE);
	for artifact in &linked {
		section.push_str("\n\n### ");
		section.push_str(artifact.title.as_str());
		section.push_str(" (");
		section.push_str(artifact.kind.as_str());
		section.push_str(")\n\nArtifact id: ");
		section.push_str(&artifact.id.to_string());
		section.push_str("\n\n");

		let entries =
			filesystem::list_regular_files(&artifact.folder, LINKED_ARTIFACTS_MAX_ENTRIES)?;
		if entries.is_empty() {
			section.push_str("(no files)");
		} else {
			let paths: Vec<&str> = entries.iter().map(|(path, _)| path.as_str()).collect();
			section.push_str(&paths.join("\n"));
			if entries.len() >= LINKED_ARTIFACTS_MAX_ENTRIES {
				section.push_str("\n(index truncated)");
			}
		}
	}
	if section.chars().count() > LINKED_ARTIFACTS_MAX_CHARS {
		let cut: String = section.chars().take(LINKED_ARTIFACTS_MAX_CHARS).collect();
		section = cut;
		section.push_str("\n\n(index truncated; read a file with `read_linked_artifact`)");
	}
	Ok(section)
}

/// Builds the per-send system prompt, ordered from general to specific: the
/// workspace/artifact base prompt, cross-chat tool guidance, the account
/// instruction and memories, then the project's context, instruction and
/// files. Injected at send time, never stored as a message.
fn build_system_prompt(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	conversation: &Conversation,
) -> Result<String> {
	let instruction = user_settings_core::get_user_settings(db, user_id)?.system_instruction;
	let project = match conversation.container.project() {
		Some(project_id) => Some(project_handlers::load_owned_project(db, user_id, project_id)?),
		None => None,
	};

	let mut system_prompt = match conversation.artifact_id {
		Some(artifact_id) => {
			let artifact = artifact_handlers::load_owned_artifact(db, user_id, artifact_id)?;
			prompts::artifact_section(artifact.kind).to_string()
		},
		None => prompts::SYSTEM.to_string(),
	};

	system_prompt.push_str("\n\n");
	system_prompt.push_str(prompts::INSTRUCTION_HIERARCHY);

	system_prompt.push_str("\n\n");
	system_prompt.push_str(prompts::CROSS_CHAT_TOOLS);

	// Linked artifacts (any kind): one light index per outgoing link; the
	// contents stay on disk, read on demand through `read_linked_artifact`.
	if let Some(artifact_id) = conversation.artifact_id {
		let section = linked_artifacts_section(db, data_dir, user_id, artifact_id)?;
		if !section.is_empty() {
			system_prompt.push_str("\n\n");
			system_prompt.push_str(&section);
		}
	}

	// Account-level: the account instruction always applies, followed by the
	// durable memory files. The profile is the only full memory content always
	// in context; the rest is an index the agent pulls through `read_memory`.
	let account_instruction =
		instruction.as_deref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
	if let Some(instruction) = account_instruction {
		system_prompt.push_str("\n\n## User instruction\n\n");
		system_prompt.push_str(&instruction);
	}

	let memories_root = memories::memories_dir(data_dir, user_id)?;
	let profile = memories::profile_block(&memories_root, memories::PROFILE_MAX_CHARS)?;
	let index = memories::index_block(&memories_root)?;

	if !profile.trim().is_empty() || !index.trim().is_empty() {
		system_prompt.push_str("\n\n## User memories\n\n");
		system_prompt.push_str(prompts::MEMORIES_PREAMBLE);

		if !profile.trim().is_empty() {
			system_prompt.push_str("\n\n### profile.md\n\n");
			system_prompt.push_str(profile.trim());
		}

		if !index.trim().is_empty() {
			system_prompt.push_str("\n\n### Memory files\n\n");
			system_prompt.push_str(prompts::MEMORY_INDEX_PREAMBLE);
			system_prompt.push_str("\n\n");
			system_prompt.push_str(index.trim());
		}
	}

	// Project-level: context, instruction, then the shared files index.
	if let Some(project) = &project {
		system_prompt.push_str("\n\n## Project\n\nProject: ");
		system_prompt.push_str(&project.title.to_string());
		system_prompt.push_str("\n\n");

		if conversation.artifact_id.is_some() {
			system_prompt.push_str(prompts::PROJECT_READONLY_FILES);
		} else {
			system_prompt.push_str(prompts::PROJECT_SHARED_WORKSPACE);
		}

		let project_instruction =
			project.instruction.as_ref().map(|i| i.to_string()).filter(|s| !s.trim().is_empty());

		if let Some(instruction) = project_instruction {
			system_prompt.push_str("\n\n## Project instruction\n\n");
			system_prompt.push_str(instruction.trim());
		}

		let files = project_handlers::file_index(data_dir, user_id, project.id)?;

		if !files.is_empty() {
			system_prompt.push_str("\n\n## Project files\n\n");
			system_prompt.push_str(prompts::PROJECT_FILES_PREAMBLE);
			system_prompt.push_str("\n\n");
			system_prompt.push_str(&files.join("\n"));
		}
	}

	Ok(system_prompt)
}

/// Everything one send request needs from its environment, bundled at the
/// call site so the signature stays small and the config flow stays visible:
/// the store, the data dir, the operator's storage limits and the `local`
/// provider endpoint.
pub struct SendEnv {
	pub db: Arc<Database>,
	pub data_dir: DataDir,
	pub limits: StorageLimits,
	pub local_models_url: Option<LocalModelsUrl>,
}

/// Sends a user message and returns the conversation's stream hub: the run
/// the reply is emitted into.
///
/// Events can be consumed through [`HubStream::stream_from`], by the sending
/// client or any reconnecting one, in order: deltas (possibly across several
/// rounds), tool-call activity, and exactly one terminal `Done`/`Error`.
/// Persistence happens inside the run: the user message is stored before
/// streaming starts, the assistant reply and each tool result as the loop
/// completes them, so history survives disconnects up to the last completed
/// round. The run outlives its first consumer — a disconnect never stops it.
pub async fn send_message(
	env: SendEnv,
	caller: Caller,
	conversation_id: ConversationId,
	payload: SendMessagePayload,
	registry: &StreamRegistry,
) -> Result<Arc<HubStream>> {
	let SendEnv {
		db,
		data_dir,
		limits,
		local_models_url,
	} = env;
	let user_id = caller.id;
	let conversation = load_owned_conversation(&db, user_id, conversation_id)?;
	// Serializes send setup with delete/stop/restore/purge for this
	// conversation, so a second send cannot start beside an active run.
	let _conversation_lock = registry.lock_conversation(conversation_id).await;

	if registry.has_active(conversation_id) {
		return Err(Error::Conflict(
			"a reply is already running for this conversation".to_string(),
		));
	}
	// Refuse over budget before writing anything; `start` re-checks under its
	// lock once the hub is needed.
	registry.ensure_startable(conversation_id, user_id)?;
	instance_settings::ensure_provider_allowed(&db, &conversation.provider, &conversation.model)?;

	// A send after the idle threshold is a return (the user came back to
	// this conversation later); the count gates background compaction. Must
	// run before the message insert, which touches `updated_at`.
	note_return(&db, &conversation)?;

	// The hard-cap gate (docs/compaction.md Path B): at 90% of the window the
	// turn never reaches the provider un-compacted. Runs before the insert so
	// a rejected send persists nothing and "try again" after compacting is a
	// clean resend.
	let (content, inputs) = payload.into_parts();
	let content_chars = content.chars().count();
	hard_cap_check(
		&db,
		&conversation,
		EstimatedTokens::new(content_chars as u64 / EST_CHARS_PER_TOKEN),
	)?;

	let api_key = provider_keys::load_key_or_empty(&db, user_id, &conversation.provider)?;
	let provider = providers::RegisteredProvider::for_id(
		&conversation.provider,
		&api_key,
		local_models_url.as_ref(),
	)?;
	// Resolved before the run starts: a settings failure after `registry.start`
	// would otherwise leave an active hub no task ever finishes.
	let zero_retention = instance_settings::provider_zero_retention(&db, &conversation.provider)?;

	// The user message and its attachment rows are written after pending
	// attachment validation, in one transaction; history building reads files
	// off disk, so both stay off the async workers.
	let user_message = Message::try_new_text(conversation.id, ChatRole::User, content.clone())?;
	let db_io = Arc::clone(&db);
	let data_dir_io = data_dir.clone();
	let limits_io = limits;
	let user_message_io = user_message.clone();
	let conversation_id = conversation.id;

	let mut messages: Vec<ChatMessage> = spawn_blocking(move || -> Result<Vec<ChatMessage>> {
		let storage = UserStorage::for_user(&data_dir_io, user_id, &limits_io)?;
		insert_user_message_with_attachments(
			&db_io,
			&storage,
			&limits_io,
			user_id,
			&user_message_io,
			inputs,
		)?;
		// Compacted conversations send the summary system message plus the
		// recency window verbatim; without a compaction this is the full
		// history, unchanged.
		get_compacted_history(
			&db_io,
			&data_dir_io,
			user_id,
			conversation_id,
			Some(user_message_io.id),
		)
	})
	.await
	.map_err(|e| Error::Chat(format!("prepare chat history: {e}")))??;

	let system_prompt = build_system_prompt(&db, &data_dir, user_id, &conversation)?;
	let linked_artifacts = match conversation.artifact_id {
		Some(artifact_id) => {
			artifact_handlers::resolve_linked_artifacts(&db, &data_dir, user_id, artifact_id)?
		},
		None => Vec::new(),
	};
	messages.insert(0, ChatMessage::system(system_prompt));

	let untitled = conversation.title.as_deref().is_none_or(|t| t.trim().is_empty());
	let hub = registry.start(
		conversation_id,
		user_id,
		if untitled {
			REPLY_LOOP_AND_TITLE_FINISHERS
		} else {
			REPLY_LOOP_FINISHERS
		},
	)?;
	// One identity-bearing line per run: which account is using which
	// provider, and how much context it pushes. Content never appears here;
	// the email is redacted by `Email::redacted`.
	let actor = caller.email.redacted();
	tracing::info!(
		user = %actor,
		provider = %conversation.provider,
		model = %conversation.model,
		messages = messages.len(),
		"chat run started (conversation {})", conversation.id
	);

	let ctx = ReplyContext {
		zero_retention,
		db,
		user_id,
		actor,
		conversation,
		local_models_url,
		limits,
		linked_artifacts,
	};

	spawn_reply_loop(ctx.clone(), data_dir, provider, messages, Arc::clone(&hub));

	// No title yet: generate one from the first message with the compacting
	// model, falling back to a truncated message. Fire-and-forget.
	if untitled {
		spawn_title_generation(ctx, content, Arc::clone(&hub));
	}

	Ok(hub)
}

/// Runs the reply loop off the request stack: `send_message` returns the
/// receiver as the SSE body immediately, while this task produces the events.
///
/// Bounded tool-call loop. File tools are scoped to the chat's workspace: the
/// linked artifact's folder when it has one, else
/// `{data_dir}/{user}/workspaces/{conversation}/`.
fn spawn_reply_loop(
	ctx: ReplyContext,
	data_dir: DataDir,
	provider: providers::RegisteredProvider,
	mut messages: Vec<ChatMessage>,
	hub: Arc<HubStream>,
) {
	spawn(async move {
		let ReplyContext {
			db,
			user_id,
			actor,
			conversation,
			zero_retention,
			limits,
			linked_artifacts,
			..
		} = ctx;
		let conversation_id = conversation.id;

		let (workspace, attachments_root) = match tool_roots(&db, &data_dir, user_id, &conversation)
		{
			Ok(roots) => roots,
			Err(e) => {
				tracing::error!("workspace path for conversation {conversation_id}: {}", e.label());
				hub.emit(ReplyEvent::Failed(ReplyError::WorkspaceUnavailable));
				hub.finish_one();
				return;
			},
		};

		let storage_root = match filesystem::user_root(&data_dir, user_id) {
			Ok(root) => root,
			Err(e) => {
				tracing::error!("storage root for user {actor}: {}", e.label());
				hub.emit(ReplyEvent::Failed(ReplyError::WorkspaceUnavailable));
				hub.finish_one();
				return;
			},
		};
		let storage =
			UserStorage::from_root(user_id, storage_root.clone(), Quota::from_limits(&limits));
		if let Err(e) = ensure_workspace(&storage, workspace.as_ref()) {
			tracing::error!("workspace setup for conversation {conversation_id}: {}", e.label());
			hub.emit(ReplyEvent::Failed(ReplyError::WorkspaceUnavailable));
			hub.finish_one();
			return;
		}

		let memories_root = match memories::memories_dir(&data_dir, user_id) {
			Ok(root) => root,
			Err(e) => {
				tracing::error!("memories path for user {actor}: {}", e.label());
				hub.emit(ReplyEvent::Failed(ReplyError::WorkspaceUnavailable));
				hub.finish_one();
				return;
			},
		};

		let project_id = conversation.container.project();
		let group_id = conversation.container.group();
		// Artifact-linked chats in a project keep the artifact folder as their
		// workspace; the project's shared folder stays readable through
		// `read_project_file`, offered only when it is not already the workspace.
		let project_files = match (project_id, conversation.artifact_id) {
			(Some(project_id), Some(_)) => {
				match project_handlers::project_dir(&data_dir, user_id, project_id) {
					Ok(folder) => Some(folder.as_ref().clone()),
					Err(e) => {
						tracing::error!(
							"project path for conversation {conversation_id}: {}",
							e.label()
						);
						hub.emit(ReplyEvent::Failed(ReplyError::WorkspaceUnavailable));
						hub.finish_one();
						return;
					},
				}
			},
			_ => None,
		};

		let tool_ctx = chat_tools::ToolContext {
			workspace,
			attachments: attachments_root,
			memories: memories_root,
			storage_root,
			search: build_search_provider(&db, user_id),
			user_id,
			db: Some(Arc::clone(&db)),
			artifact_id: conversation.artifact_id,
			project_id,
			group_id,
			project_files,
			linked_artifacts,
			conversation_id,
			conversation_private: conversation.private,
			limits,
		};
		let tools = chat_tools::registered_tools(&tool_ctx);
		let mut accumulated = String::new();
		let mut accumulated_reasoning = String::new();
		let mut inline_images = attachments::InlineImageBudget::new();

		for round in 0..MAX_TOOL_ROUNDS {
			// A stop request ends the run between rounds: what the model
			// produced so far is persisted, like a completed round.
			if hub.is_cancelled() {
				persist_assistant_reply(
					&db,
					&conversation,
					round,
					&accumulated,
					&accumulated_reasoning,
					None,
					None,
				);
				hub.emit(ReplyEvent::Provider(ProviderEvent::Done {
					tool_calls: Vec::new(),
					finish_reason: Some(FinishReason::Stop),
					usage: None,
				}));
				hub.finish_one();
				return;
			}

			let request = ChatRequest {
				model: conversation.model.to_string(),
				messages: messages.clone(),
				tools: tools.clone(),
				effort: conversation.effort,
				zero_retention,
				session_id: Some(providers::session_id(&conversation_id)),
			};

			let mut stream = match provider.stream_chat(request).await {
				Ok(s) => s,
				Err(e) => {
					tracing::error!(
						user = %actor,
						provider = %conversation.provider,
						model = %conversation.model,
						effort = conversation.effort.map(|e| e.as_str()).unwrap_or("default"),
						zero_retention = zero_retention.value(),
						messages = messages.len(),
						round,
						error = %e.label(),
						"provider stream start (conversation {conversation_id})"
					);
					hub.emit(ReplyEvent::Failed(ReplyError::from_error(e)));
					hub.finish_one();
					return;
				},
			};

			let mut round_tool_calls: Vec<ToolCall> = Vec::new();
			let mut round_usage: Option<Usage> = None;
			let mut cancelled = false;

			while let Some(event) = stream.next().await {
				if hub.is_cancelled() {
					cancelled = true;
					break;
				}
				match event {
					ProviderEvent::Delta(delta) => {
						accumulated.push_str(&delta);
						hub.emit(ReplyEvent::Provider(ProviderEvent::Delta(delta)));
					},
					ProviderEvent::ToolDelta(call) => {
						hub.emit(ReplyEvent::Provider(ProviderEvent::ToolDelta(call)));
					},
					ProviderEvent::ReasoningDelta(text) => {
						accumulated_reasoning.push_str(&text);
						hub.emit(ReplyEvent::Provider(ProviderEvent::ReasoningDelta(text)));
					},
					ProviderEvent::Done {
						tool_calls,
						usage,
						..
					} => {
						round_tool_calls = tool_calls;
						round_usage = usage;
					},
					ProviderEvent::Error(error) => {
						// Typed safe metadata only: log the failure class, never
						// upstream text.
						tracing::error!(
							user = %actor,
							provider = %conversation.provider,
							model = %conversation.model,
							effort = conversation.effort.map(|e| e.as_str()).unwrap_or("default"),
							zero_retention = zero_retention.value(),
							messages = messages.len(),
							round,
							error = error.code(),
							"provider stream error (conversation {conversation_id})"
						);
						persist_assistant_reply(
							&db,
							&conversation,
							round,
							&accumulated,
							&accumulated_reasoning,
							None,
							None,
						);
						hub.emit(ReplyEvent::Failed(ReplyError::Provider(error)));
						hub.finish_one();
						return;
					},
				}
			}

			if cancelled {
				// Stop mid-round: the partial text persists so history
				// matches what the client saw, and the terminal Done closes
				// the run cleanly.
				persist_assistant_reply(
					&db,
					&conversation,
					round,
					&accumulated,
					&accumulated_reasoning,
					None,
					None,
				);
				hub.emit(ReplyEvent::Provider(ProviderEvent::Done {
					tool_calls: Vec::new(),
					finish_reason: Some(FinishReason::Stop),
					usage: None,
				}));
				hub.finish_one();
				return;
			}

			if round_tool_calls.is_empty() {
				persist_assistant_reply(
					&db,
					&conversation,
					round,
					&accumulated,
					&accumulated_reasoning,
					None,
					round_usage.as_ref(),
				);
				hub.emit(ReplyEvent::Provider(ProviderEvent::Done {
					tool_calls: Vec::new(),
					finish_reason: Some(FinishReason::Stop),
					usage: round_usage,
				}));
				hub.finish_one();
				return;
			}

			// Assistant turn with tool calls must be persisted and replayed,
			// then each result stored and appended before the next round.
			let calls_json =
				serde_json::to_string(&round_tool_calls).unwrap_or_else(|_| "[]".to_string());

			persist_assistant_reply(
				&db,
				&conversation,
				round,
				&accumulated,
				&accumulated_reasoning,
				Some(&calls_json),
				round_usage.as_ref(),
			);

			messages.push(ChatMessage {
				role: providers::ChatRole::Assistant,
				content: ChatContent::Text(std::mem::take(&mut accumulated)),
				tool_call_id: None,
				tool_calls: round_tool_calls.clone(),
			});
			accumulated_reasoning.clear();

			for call in &round_tool_calls {
				let call_owned = call.clone();
				let tool_ctx = tool_ctx.clone();
				let executed = if tool_ctx.search.is_some()
					&& matches!(call.name.as_str(), "web_search" | "web_fetch")
				{
					// Web tools are pure async network IO: no spawn_blocking.
					chat_tools::execute_web_tool(&call_owned, &tool_ctx).await
				} else {
					// Tool execution does filesystem IO: keep it off the async
					// workers.
					spawn_blocking(move || chat_tools::execute_tool(&call_owned, &tool_ctx))
						.await
						.unwrap_or_else(|e| Err(Error::Chat(format!("tool task failed: {e}"))))
				};
				let output = match executed {
					Ok(output) => output,
					// errors go back to the model, not to the client
					Err(e) => chat_tools::ToolOutput::Text(format!("tool error: {e}")),
				};
				// The stored text: image results persist their note, not the
				// bytes — the model re-views the file through the tool when
				// it needs the image again. Live images obey the same
				// per-image and aggregate inline budget as user attachments.
				let (stored, content) = match &output {
					chat_tools::ToolOutput::Text(text) => {
						(text.clone(), ChatContent::Text(text.clone()))
					},
					chat_tools::ToolOutput::Image(image) => {
						let reservation = StoredBytes::new(image.data().len() as u64);
						if inline_images.try_reserve(reservation) {
							(
								image.note().to_string(),
								ChatContent::Multimodal(vec![
									ChatPart::Text(image.note().to_string()),
									ChatPart::Image {
										media_type: image.media_type(),
										data: BASE64.encode(image.data()),
									},
								]),
							)
						} else {
							let omitted = format!(
								"{}; image omitted: over the inline image budget",
								image.note()
							);
							(omitted.clone(), ChatContent::Text(omitted))
						}
					},
				};
				if let Err(e) = ToolCallId::try_new(&call.id)
					.and_then(|call_id| {
						Message::try_new_tool_response(conversation_id, call_id, stored.clone())
					})
					.and_then(|message| insert_message(&db, user_id, &message))
				{
					tracing::error!(
						"persist tool result (conversation {conversation_id}): {}",
						e.label()
					);
				}
				messages.push(ChatMessage {
					role: providers::ChatRole::Tool,
					content,
					tool_call_id: Some(call.id.clone()),
					tool_calls: Vec::new(),
				});
			}
		}

		tracing::warn!("tool loop hit {MAX_TOOL_ROUNDS} rounds (conversation {conversation_id})");
		hub.emit(ReplyEvent::Failed(ReplyError::ToolRoundLimit));
		hub.finish_one();
	});
}

/// The search provider for the tool loop, when the admin turned web search
/// on and the user has a key stored for it. Anything else returns `None`:
/// the web tools are simply not offered, and the model never sees them.
/// No stored key is a normal, quiet case; only unexpected failures warn.
fn build_search_provider(db: &Database, user_id: UserId) -> Option<RegisteredSearchProvider> {
	let actor = redacted_email(db, user_id);
	let provider_id = match instance_settings::load_web_search(db) {
		Ok(Some(id)) => id,
		Ok(None) => return None,
		Err(e) => {
			tracing::warn!("web search settings unavailable for user {actor}: {}", e.label());
			return None;
		},
	};
	let key = match provider_keys::load_key(db, user_id, &provider_id) {
		Ok(key) => key,
		Err(Error::NotFound(_)) => return None,
		Err(e) => {
			tracing::warn!("search key for `{provider_id}` unavailable: {}", e.label());
			return None;
		},
	};
	match RegisteredSearchProvider::for_id(&provider_id, &key) {
		Ok(provider) => Some(provider),
		Err(e) => {
			tracing::warn!("search provider `{provider_id}` unavailable: {}", e.label());
			None
		},
	}
}

// --- Title generation ---

/// Fire-and-forget title generation for an untitled conversation's first
/// message. Uses the compacting model configured for the conversation's
/// provider when there is one, else the conversation's own model — a valid,
/// keyed model by construction. The generated title is stored and also pushed
/// as a `Title` event into the run's hub, so the client updates the sidebar
/// live; the run only completes once this task has finished, so reconnecting
/// clients still receive the title event.
fn spawn_title_generation(ctx: ReplyContext, first_message: String, hub: Arc<HubStream>) {
	spawn(async move {
		let conversation_id = ctx.conversation.id;
		let title = match generate_title(&ctx, &first_message).await {
			Ok(text) => Title::try_new(&candidate_title(&text))
				.ok()
				.or_else(|| fallback_title(&first_message)),
			Err(e) => {
				tracing::debug!("title generation (conversation {conversation_id}): {}", e.label());
				fallback_title(&first_message)
			},
		};
		// A title that does not even validate leaves the conversation untitled.
		if let Some(title) = title {
			match ctx.db.execute(
				schemas::CONVERSATIONS_UPDATE_TITLE,
				vec![
					DbValue::Text(conversation_id.to_string()),
					DbValue::Text(title.to_string()),
					DbValue::Text(ctx.user_id.to_string()),
				],
			) {
				Ok(1) => {
					if let Some(artifact_id) = ctx.conversation.artifact_id
						&& let Err(e) = artifact_handlers::adopt_chat_title(
							&ctx.db,
							ctx.user_id,
							artifact_id,
							conversation_id,
							&title,
						) {
						tracing::warn!(
							"adopt title on artifact (conversation {conversation_id}): {e}"
						);
					}
					hub.emit(ReplyEvent::Title(title.to_string()));
				},
				Ok(_) => tracing::debug!(
					"title generation skipped for deleted conversation {conversation_id}"
				),
				Err(e) => {
					tracing::error!("store title (conversation {conversation_id}): {}", e.label())
				},
			}
		}
		hub.finish_one();
	});
}

/// One small request (collected from the stream) asking the task model
/// for a title. The model follows the account's run-tasks-locally setting
/// (`resolve_task_model`).
async fn generate_title(ctx: &ReplyContext, first_message: &str) -> Result<String> {
	let conversation = &ctx.conversation;
	let (provider_id, model) = instance_settings::resolve_task_model(
		&ctx.db,
		ctx.user_id,
		&conversation.provider,
		conversation.model.clone(),
	)?;
	let api_key = provider_keys::load_key_or_empty(&ctx.db, ctx.user_id, &provider_id)?;
	let zero_retention = instance_settings::provider_zero_retention(&ctx.db, &provider_id)?;
	let provider = providers::RegisteredProvider::for_id(
		&provider_id,
		&api_key,
		ctx.local_models_url.as_ref(),
	)?;

	let request = providers::ChatRequest {
		model: model.to_string(),
		messages: vec![
			providers::ChatMessage::system(prompts::TITLE),
			providers::ChatMessage::user(first_message.chars().take(500).collect::<String>()),
		],
		tools: Vec::new(),
		effort: None,
		zero_retention,
		session_id: Some(providers::session_id(&ctx.conversation.id)),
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
						&ctx.db,
						ctx.user_id,
						&provider_id,
						&model,
						TaskType::Title,
						&usage,
					) {
					tracing::warn!("record title usage ({}): {}", ctx.conversation.id, e.label());
				}
				break;
			},
			ProviderEvent::Error(error) => return Err(Error::Provider(error)),
			_ => {},
		}
	}
	Ok(text)
}

/// The model's first line as a title candidate: quotes stripped, truncated to
/// a `Title`-length candidate. The type still validates the construction.
fn candidate_title(raw: &str) -> String {
	raw.trim()
		.lines()
		.next()
		.unwrap_or_default()
		.trim_matches(|c| c == '"' || c == '\'')
		.trim()
		.chars()
		.take(TITLE_MAX_CHARS)
		.collect()
}

/// Truncated first words of the message, for when the compacting model is not
/// configured or fails. `None` when even the message yields nothing — the
/// conversation then stays untitled.
fn fallback_title(first_message: &str) -> Option<Title> {
	let words = first_message.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
	Title::try_new(&words.chars().take(TITLE_MAX_CHARS).collect::<String>()).ok()
}

/// Per-conversation tool workspace: `{data_dir}/{user}/workspaces/{conversation}`.
/// The file tools work here in a plain chat; the workspace-file route shares it.
pub(crate) fn workspace_dir(
	data_dir: &DataDir,
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<ConversationPath> {
	filesystem::safe_path(data_dir.as_str(), workspace_relative(user_id, conversation_id)?.as_str())
		.and_then(ConversationPath::try_new)
}

/// A conversation workspace path relative to the data dir.
pub(crate) fn workspace_relative(
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<RelativePath> {
	RelativePath::try_new(&format!("{user_id}/workspaces/{conversation_id}"))
}

/// The file-tool workspace and attachments root for a conversation: a chat
/// linked to an artifact works in the artifact folder, a chat in a project in
/// the project's shared folder, a plain chat in its own workspace. Attachments
/// always stay in the conversation workspace, returned alongside so
/// `view_image` can still find them from an artifact chat.
pub(crate) fn tool_roots(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	conversation: &Conversation,
) -> Result<(ToolWorkspace, ConversationPath)> {
	let attachments = workspace_dir(data_dir, user_id, conversation.id)?;
	let workspace: ToolWorkspace = match conversation.artifact_id {
		Some(artifact_id) => {
			let artifact = artifact_handlers::load_owned_artifact(db, user_id, artifact_id)?;
			artifact_handlers::artifact_dir(data_dir, user_id, artifact.id)?.into()
		},
		None => match conversation.container.project() {
			Some(project_id) => {
				project_handlers::project_dir(data_dir, user_id, project_id)?.into()
			},
			None => attachments.clone().into(),
		},
	};
	Ok((workspace, attachments))
}

/// Loads one workspace file for serving to its owner. Ownership first
/// (another user's conversation reads as not found), then the raw URL path is
/// validated into a `RelativePath`, confined under the workspace by
/// `safe_path`, and read through `read_regular_file` (symlinks and
/// non-regular files rejected, size checked before reading). A chat linked to
/// an artifact serves the artifact folder instead of its own workspace, like
/// the file tools. Every failure reads as not found, so the endpoint cannot
/// leak what exists.
pub fn load_workspace_file(
	db: &Database,
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	conversation_id: ConversationId,
	raw_path: &str,
) -> Result<filesystem::ServedFile> {
	let not_found = || Error::NotFound("file not found".to_string());

	let conversation = load_owned_conversation(db, user_id, conversation_id)?;
	let (workspace, _) =
		tool_roots(db, data_dir, user_id, &conversation).map_err(|_| not_found())?;

	filesystem::serve_file_under(workspace.as_ref(), raw_path, limits.max_upload_bytes as u64)
		.map_err(|_| not_found())
}

/// Audience claim that separates workspace preview tokens from session access
/// tokens (and from artifact preview tokens, which carry their own audience).
pub const WORKSPACE_PREVIEW_TOKEN_AUDIENCE: &str = "workspace-preview";

/// Claims of a workspace preview token: scoped to one user and one
/// conversation, audience-marked so it cannot be replayed as a session access
/// token or authenticate the artifact preview routes.
#[derive(Clone, Serialize, Deserialize)]
pub struct WorkspacePreviewClaims {
	pub sub: UserId,
	pub conv: ConversationId,
	pub aud: String,
	pub exp: UnixSeconds,
	pub iat: UnixSeconds,
	pub jti: JwtId,
	/// The user's session generation at mint time; required so old preview
	/// tokens fail closed and a password reset invalidates live previews.
	pub sv: SessionVersion,
}

/// Mints a short-lived preview token for one conversation workspace the
/// caller owns. Not owned or unknown reads as not found (no token for
/// anything else). Mirrors the artifact preview token; only the audience and
/// the claim field differ.
pub fn mint_workspace_preview_token(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
	jwt_secret: &JwtSecret,
) -> Result<MintedPreviewToken> {
	load_owned_conversation(db, user_id, conversation_id)?;
	let user = db
		.get_record::<User>(schemas::USERS_FIND_BY_ID, vec![DbValue::Text(user_id.to_string())])?
		.ok_or(Error::InvalidToken)?;

	let now = Utc::now().timestamp() as usize;
	let jti = JwtId::new();
	let claims = WorkspacePreviewClaims {
		sub: user_id,
		conv: conversation_id,
		aud: WORKSPACE_PREVIEW_TOKEN_AUDIENCE.to_string(),
		exp: UnixSeconds::new(now + artifact_handlers::PREVIEW_TOKEN_TTL_SECS),
		iat: UnixSeconds::new(now),
		jti,
		sv: user.session_version,
	};
	let key =
		EncodingKey::from_secret(jwt_secret.as_bytes()).map_err(|e| Error::Auth(e.to_string()))?;

	let token = encode(&Header::default(), &claims, &key)
		.map_err(|e| Error::Auth(e.to_string()))
		.map(PreviewToken::new)?;

	Ok(MintedPreviewToken {
		token,
		jti,
	})
}

/// Verifies a workspace preview token and returns the user and token id it
/// carries. The conversation id must match the claim, and the audience/expiry
/// checks reject session tokens, artifact tokens, tampered tokens and expired
/// previews.
pub fn verify_workspace_preview_token(
	token: &PreviewToken,
	jwt_secret: &JwtSecret,
	conversation_id: ConversationId,
) -> Result<VerifiedPreviewToken> {
	let key = DecodingKey::from_secret(jwt_secret.as_bytes())?;
	let mut validation = Validation::new(Algorithm::HS256);

	validation.set_audience(&[WORKSPACE_PREVIEW_TOKEN_AUDIENCE]);
	validation.set_required_spec_claims(&["exp", "aud"]);

	let claims = decode::<WorkspacePreviewClaims>(token.expose(), &key, &validation)?.claims;

	if claims.conv != conversation_id {
		return Err(Error::InvalidToken);
	}

	Ok(VerifiedPreviewToken {
		user_id: claims.sub,
		jti: claims.jti,
		session_version: claims.sv,
	})
}

/// Verifies a workspace preview token against the live session: signature and
/// claims, then the owner's existence and current session version. A password
/// reset invalidates every live preview token.
pub fn verify_workspace_preview_session(
	db: &Database,
	token: &PreviewToken,
	jwt_secret: &JwtSecret,
	conversation_id: ConversationId,
) -> Result<VerifiedPreviewToken> {
	let verified = verify_workspace_preview_token(token, jwt_secret, conversation_id)?;
	let user = db
		.get_record::<User>(
			schemas::USERS_FIND_BY_ID,
			vec![DbValue::Text(verified.user_id.to_string())],
		)?
		.ok_or(Error::InvalidToken)?;

	if user.session_version != verified.session_version {
		return Err(Error::InvalidToken);
	}

	Ok(verified)
}

fn ensure_workspace(storage: &UserStorage, path: &SafePath) -> Result<()> {
	let relative = storage.relative_to(path)?;
	storage.with_lock(|guard| guard.create_dir(&relative))
}

fn persist_assistant_reply(
	db: &Database,
	conversation: &Conversation,
	round: usize,
	accumulated: &str,
	reasoning: &str,
	tool_calls_json: Option<&str>,
	usage: Option<&Usage>,
) {
	if accumulated.trim().is_empty()
		&& reasoning.trim().is_empty()
		&& tool_calls_json.is_none()
		&& usage.is_none()
	{
		return;
	}

	let conversation_id = conversation.id;
	let content = accumulated.to_string();
	let message = match tool_calls_json {
		Some(json) => Message::try_new_assistant_tool_calls(
			conversation_id,
			content,
			reasoning.to_string(),
			json.to_string(),
		),
		None => Message::try_new_assistant(conversation_id, content, reasoning.to_string()),
	};
	match message {
		Ok(mut message) => {
			if let Some(usage) = usage {
				message.prompt_tokens = Some(usage.prompt_tokens);
				message.completion_tokens = Some(usage.completion_tokens);
				message.cached_tokens = usage.cached_tokens;
				message.cost_usd = match usage_accounting::resolve_cost(
					db,
					&conversation.provider,
					&conversation.model,
					usage,
				) {
					Ok(cost) => cost,
					Err(e) => {
						tracing::error!("resolve usage cost (round {round}): {}", e.label());
						usage.cost
					},
				};
			}
			if let Err(e) = insert_message(db, conversation.user_id, &message) {
				tracing::error!("persist assistant reply (round {round}): {}", e.label());
			}
		},
		Err(e) => tracing::error!("build assistant reply (round {round}): {}", e.label()),
	}
}

#[cfg(test)]
#[path = "conversations.test.rs"]
mod test;
