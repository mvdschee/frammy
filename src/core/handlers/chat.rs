use crate::{
	Error, Result,
	core::{
		handlers::{
			auth::rate_limit, chat_tools, filesystem, provider_settings, providers as provider_keys,
		},
		models::chat::{ChatRole, Conversation, ConversationId, Message},
		models::config::DataDir,
		models::filesystem::ConversationPath,
		models::providers::ProviderId,
		prompts::chat_prompt,
	},
	repository::{CacheRepository, Database, DbValue, schemas},
	services::providers::{
		self, ChatMessage, ChatRequest, Provider, ProviderEvent, ToolCall, ToolDef,
	},
};
use chrono::Utc;
use futures_util::StreamExt;
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;

const SEND_LIMIT: u32 = 20;
const SEND_WINDOW: Duration = Duration::from_secs(60);

/// Max tool-call rounds per user message, so a looping model cannot spin.
const MAX_TOOL_ROUNDS: usize = 4;

/// Longest conversation title we store or display.
const TITLE_MAX_CHARS: usize = 60;

// --- Request payloads ---

#[derive(Debug, Clone, serde::Deserialize)]
pub struct CreateConversationPayload {
	pub title: Option<String>,
	pub provider: String,
	pub model: String,
	/// Reasoning effort; absent or null = provider default.
	pub effort: Option<providers::Effort>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct UpdateConversationPayload {
	pub title: Option<String>,
	pub provider: Option<String>,
	pub model: Option<String>,
	/// Double option: absent = leave unchanged, null = clear to provider
	/// default, a value = set it.
	pub effort: Option<Option<providers::Effort>>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct SendMessagePayload {
	pub content: String,
}

// --- Conversation CRUD ---

pub fn create_conversation(
	db: &Database,
	user_id: Uuid,
	payload: CreateConversationPayload,
) -> Result<Conversation> {
	let conversation = Conversation::try_new(
		user_id,
		payload.title,
		payload.provider,
		payload.model,
		payload.effort,
	)?;

	db.execute(
		schemas::CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.user_id.to_string()),
			DbValue::Text(conversation.title.clone().unwrap_or_default()),
			DbValue::Text(conversation.provider.clone()),
			DbValue::Text(conversation.model.clone()),
			DbValue::from_option_text(conversation.effort.map(|e| e.as_str().to_string())),
			DbValue::Text(conversation.created_at.to_rfc3339()),
			DbValue::Text(conversation.updated_at.to_rfc3339()),
		],
	)?;
	Ok(conversation)
}

pub fn list_conversations(db: &Database, user_id: Uuid) -> Result<Vec<Conversation>> {
	db.get_records(schemas::CONVERSATIONS_LIST_BY_USER, vec![DbValue::Text(user_id.to_string())])
}

/// Loads a conversation with the ownership check: another user's conversation
/// reads as not found (no existence leak).
fn load_owned_conversation(
	db: &Database,
	user_id: Uuid,
	conversation_id: ConversationId,
) -> Result<Conversation> {
	let conversation: Option<Conversation> = db.get_record(
		schemas::CONVERSATIONS_FIND_BY_ID,
		vec![DbValue::Text(conversation_id.to_string())],
	)?;

	match conversation {
		Some(c) if c.user_id == user_id => Ok(c),
		_ => Err(Error::NotFound("conversation not found".to_string())),
	}
}

pub fn get_messages(
	db: &Database,
	user_id: Uuid,
	conversation_id: ConversationId,
) -> Result<Vec<Message>> {
	load_owned_conversation(db, user_id, conversation_id)?;

	db.get_records(
		schemas::MESSAGES_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string())],
	)
}

pub fn update_conversation(
	db: &Database,
	user_id: Uuid,
	conversation_id: ConversationId,
	payload: UpdateConversationPayload,
) -> Result<Conversation> {
	let mut conversation = load_owned_conversation(db, user_id, conversation_id)?;

	if let Some(title) = payload.title {
		conversation.title = if title.trim().is_empty() {
			None
		} else {
			Some(title)
		};
	}
	if let Some(provider) = payload.provider {
		conversation.provider = provider;
	}
	if let Some(model) = payload.model {
		conversation.model = model;
	}
	if let Some(effort) = payload.effort {
		conversation.effort = effort;
	}
	// re-run construction validation on the new combination
	Conversation::try_new(
		conversation.user_id,
		conversation.title.clone(),
		conversation.provider.clone(),
		conversation.model.clone(),
		conversation.effort,
	)?;
	conversation.updated_at = Utc::now();

	db.execute(
		schemas::CONVERSATIONS_UPDATE_SETTINGS,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.title.clone().unwrap_or_default()),
			DbValue::Text(conversation.provider.clone()),
			DbValue::Text(conversation.model.clone()),
			DbValue::from_option_text(conversation.effort.map(|e| e.as_str().to_string())),
			DbValue::Text(conversation.updated_at.to_rfc3339()),
		],
	)?;
	Ok(conversation)
}

pub fn delete_conversation(
	db: &Database,
	user_id: Uuid,
	conversation_id: ConversationId,
) -> Result<()> {
	load_owned_conversation(db, user_id, conversation_id)?;

	db.execute(
		schemas::MESSAGES_DELETE_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string())],
	)?;
	db.execute(schemas::CONVERSATIONS_DELETE, vec![DbValue::Text(conversation_id.to_string())])?;
	Ok(())
}

// --- Message storage helpers ---

fn insert_message(db: &Database, message: &Message) -> Result<()> {
	db.execute(
		schemas::MESSAGES_INSERT,
		vec![
			DbValue::Text(message.id.to_string()),
			DbValue::Text(message.conversation_id.to_string()),
			DbValue::Text(message.role.as_str().to_string()),
			DbValue::Text(message.content.clone()),
			DbValue::from_option_text(message.tool_call_id.clone()),
			DbValue::from_option_text(message.tool_calls_json.clone()),
			DbValue::Text(message.created_at.to_rfc3339()),
		],
	)?;
	db.execute(
		schemas::CONVERSATIONS_TOUCH,
		vec![
			DbValue::Text(message.conversation_id.to_string()),
			DbValue::Text(Utc::now().to_rfc3339()),
		],
	)?;
	Ok(())
}

/// Storage row → provider-facing message. Tool calls stay the raw JSON string
/// the model produced.
pub fn to_chat_message(m: &Message) -> Result<ChatMessage> {
	let tool_calls = match m.tool_calls_json.as_deref() {
		None | Some("") => Vec::new(), // "" rows are legacy NULLs written as empty strings
		Some(json) => serde_json::from_str::<Vec<ToolCall>>(json).map_err(|e| {
			Error::Database(format!("corrupt tool_calls_json in message {}: {e}", m.id))
		})?,
	};

	Ok(ChatMessage {
		role: match m.role {
			ChatRole::System => providers::ChatRole::System,
			ChatRole::User => providers::ChatRole::User,
			ChatRole::Assistant => providers::ChatRole::Assistant,
			ChatRole::Tool => providers::ChatRole::Tool,
		},
		content: m.content.clone(),
		tool_call_id: m.tool_call_id.clone(),
		tool_calls,
	})
}

// --- Message send + tool-call loop ---

/// Sends a user message and returns the reply stream.
///
/// The stream emits, in order: deltas (possibly across several rounds),
/// tool-call activity, and exactly one terminal `Done`/`Error`. Persistence
/// happens inside the stream: the user message is stored before streaming
/// starts, the assistant reply and each tool result as the loop completes
/// them, so history survives disconnects up to the last completed round.
pub async fn send_message(
	db: std::sync::Arc<Database>,
	cache: std::sync::Arc<CacheRepository>,
	data_dir: DataDir,
	user_id: Uuid,
	conversation_id: ConversationId,
	payload: SendMessagePayload,
) -> Result<providers::ProviderStream> {
	rate_limit(&cache, &format!("chat-send:{user_id}"), SEND_LIMIT, SEND_WINDOW)?;

	if payload.content.trim().is_empty() {
		return Err(Error::Chat("message must not be empty".to_string()));
	}

	let conversation = load_owned_conversation(&db, user_id, conversation_id)?;
	let api_key =
		provider_keys::load_key(&db, user_id, &ProviderId::try_new(&conversation.provider)?)?;
	let provider = providers::RegisteredProvider::for_id(
		&ProviderId::try_new(&conversation.provider)?,
		&api_key,
	)?;

	// store the user message before anything streams
	let user_message =
		Message::try_new_text(conversation.id, ChatRole::User, payload.content.clone())?;
	insert_message(&db, &user_message)?;

	let history: Vec<Message> = db.get_records(
		schemas::MESSAGES_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation.id.to_string())],
	)?;
	let mut messages: Vec<ChatMessage> =
		history.iter().map(to_chat_message).collect::<Result<Vec<_>>>()?;

	let (tx, rx) = mpsc::channel::<ProviderEvent>(32);
	let zero_retention =
		provider_settings::provider_zero_retention(&db, user_id, &conversation.provider)?;

	spawn_reply_loop(
		db.clone(),
		data_dir,
		user_id,
		conversation.id,
		conversation.model.clone(),
		conversation.effort,
		zero_retention,
		provider,
		messages,
		tx.clone(),
	);

	// No title yet: generate one from the first message with the compacting
	// model, falling back to a truncated message. Fire-and-forget.
	if conversation.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
		spawn_title_generation(
			db,
			user_id,
			conversation.id,
			conversation.provider.clone(),
			conversation.model.clone(),
			zero_retention,
			payload.content,
			tx.clone(),
		);
	}

	Ok(Box::pin(tokio_stream::wrappers::ReceiverStream::new(rx)))
}

/// Runs the reply loop off the request stack: `send_message` returns the
/// receiver as the SSE body immediately, while this task produces the events.
///
/// Bounded tool-call loop. Every tool is scoped to the conversation's
/// workspace: `{data_dir}/{user}/workspaces/{conversation}/`.
#[allow(clippy::too_many_arguments)]
fn spawn_reply_loop(
	db: std::sync::Arc<Database>,
	data_dir: DataDir,
	user_id: Uuid,
	conversation_id: ConversationId,
	model: String,
	effort: Option<providers::Effort>,
	zero_retention: bool,
	provider: providers::RegisteredProvider,
	mut messages: Vec<ChatMessage>,
	tx: mpsc::Sender<ProviderEvent>,
) {
	tokio::spawn(async move {
		let workspace = match workspace_dir(&data_dir, user_id, conversation_id) {
			Ok(w) => w,
			Err(e) => {
				tracing::error!("workspace path for conversation {conversation_id}: {e}");
				let _ = tx
					.send(ProviderEvent::Error("workspace could not be prepared".to_string()))
					.await;
				return;
			},
		};
		if let Err(e) = ensure_workspace(&workspace) {
			tracing::error!("workspace setup for conversation {conversation_id}: {e}");
			let _ =
				tx.send(ProviderEvent::Error("workspace could not be prepared".to_string())).await;
			return;
		}
		let tools = chat_tools::registered_tools(&workspace);
		let mut accumulated = String::new();

		for round in 0..MAX_TOOL_ROUNDS {
			let request = ChatRequest {
				model: model.clone(),
				messages: messages.clone(),
				tools: tools.clone(),
				effort,
				zero_retention,
			};

			let mut stream = match provider.stream_chat(request).await {
				Ok(s) => s,
				Err(e) => {
					tracing::error!("provider stream start (conversation {conversation_id}): {e}");
					let _ = tx
						.send(ProviderEvent::Error("the model provider is unavailable".to_string()))
						.await;
					return;
				},
			};

			let mut round_tool_calls: Vec<ToolCall> = Vec::new();
			while let Some(event) = stream.next().await {
				match event {
					ProviderEvent::Delta(delta) => accumulated.push_str(&delta),
					ProviderEvent::ToolDelta(value) => {
						let _ = tx.send(ProviderEvent::ToolDelta(value)).await;
					},
					ProviderEvent::ReasoningDelta(text) => {
						let _ = tx.send(ProviderEvent::ReasoningDelta(text)).await;
					},
					ProviderEvent::Done {
						tool_calls,
						..
					} => round_tool_calls = tool_calls,
					ProviderEvent::Error(message) => {
						tracing::error!(
							"provider stream error (conversation {conversation_id}): {message}"
						);
						persist_assistant_reply(&db, conversation_id, round, &accumulated, None);
						let _ = tx.send(ProviderEvent::Error(message)).await;
						return;
					},
					// Only ever emitted by the title-generation task on the
					// channel's send side, never by a provider.
					ProviderEvent::Title(_) => {},
				}
			}

			if round_tool_calls.is_empty() {
				persist_assistant_reply(&db, conversation_id, round, &accumulated, None);
				let _ = tx
					.send(ProviderEvent::Done {
						tool_calls: Vec::new(),
						finish_reason: Some("stop".to_string()),
					})
					.await;
				return;
			}

			// Assistant turn with tool calls must be persisted and replayed,
			// then each result appended before the next round.
			let calls_json =
				serde_json::to_string(&round_tool_calls).unwrap_or_else(|_| "[]".to_string());
			persist_assistant_reply(&db, conversation_id, round, &accumulated, Some(&calls_json));
			messages.push(ChatMessage {
				role: providers::ChatRole::Assistant,
				content: std::mem::take(&mut accumulated),
				tool_call_id: None,
				tool_calls: round_tool_calls.clone(),
			});

			for call in &round_tool_calls {
				let result = chat_tools::execute_tool(call, &workspace);
				let content = match result {
					Ok(output) => output,
					Err(e) => {
						// errors go back to the model, not to the client
						format!("tool error: {e}")
					},
				};
				tracing::debug!(
					"tool {} on conversation {conversation_id}: {}",
					call.name,
					content
				);
				messages.push(ChatMessage {
					role: providers::ChatRole::Tool,
					content,
					tool_call_id: Some(call.id.clone()),
					tool_calls: Vec::new(),
				});
			}
		}

		tracing::warn!("tool loop hit {MAX_TOOL_ROUNDS} rounds (conversation {conversation_id})");
		let _ = tx
			.send(ProviderEvent::Error(
				"the model kept requesting tools and the round limit was reached".to_string(),
			))
			.await;
	});
}

// --- Title generation ---

/// Fire-and-forget title generation for an untitled conversation's first
/// message. Uses the user's compacting model when one is configured, run on
/// the conversation's provider (its key is the one loaded), else the
/// conversation's own model — a valid, keyed model by construction. The
/// generated title is stored and also pushed as a `Title` event on the
/// message stream, so the client updates the sidebar live; holding the
/// sender keeps the SSE stream open until this task finishes.
#[allow(clippy::too_many_arguments)]
fn spawn_title_generation(
	db: std::sync::Arc<Database>,
	user_id: Uuid,
	conversation_id: ConversationId,
	provider: String,
	conversation_model: String,
	zero_retention: bool,
	first_message: String,
	notify: mpsc::Sender<ProviderEvent>,
) {
	tokio::spawn(async move {
		let title = match generate_title(
			&db,
			user_id,
			&provider,
			&conversation_model,
			zero_retention,
			&first_message,
		)
		.await
		{
			Ok(title) => title,
			Err(e) => {
				tracing::debug!("title generation (conversation {conversation_id}): {e}");
				fallback_title(&first_message)
			},
		};
		if let Err(e) = db.execute(
			schemas::CONVERSATIONS_UPDATE_TITLE,
			vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(title.clone())],
		) {
			tracing::error!("store title (conversation {conversation_id}): {e}");
		}
		let _ = notify.send(ProviderEvent::Title(title)).await;
	});
}

/// One small non-streaming-shaped request (collected from the stream) asking
/// the compacting model for a title.
async fn generate_title(
	db: &Database,
	user_id: Uuid,
	provider: &str,
	conversation_model: &str,
	zero_retention: bool,
	first_message: &str,
) -> Result<String> {
	let provider_id = ProviderId::try_new(provider)?;
	let model = provider_settings::load_compaction_model(db, user_id, provider)?
		.map(|m| m.to_string())
		.unwrap_or_else(|| conversation_model.to_string());
	let api_key = provider_keys::load_key(db, user_id, &provider_id)?;
	let provider = providers::RegisteredProvider::for_id(&provider_id, &api_key)?;

	let request = providers::ChatRequest {
		model,
		messages: vec![
			providers::ChatMessage::system(chat_prompt::TITLE),
			providers::ChatMessage::user(first_message.chars().take(500).collect::<String>()),
		],
		tools: Vec::new(),
		effort: None,
		zero_retention,
	};

	let mut stream = provider.stream_chat(request).await?;
	let mut text = String::new();
	while let Some(event) = stream.next().await {
		match event {
			ProviderEvent::Delta(delta) => text.push_str(&delta),
			ProviderEvent::Done {
				..
			} => break,
			ProviderEvent::Error(message) => return Err(Error::Chat(message)),
			_ => {},
		}
	}
	Ok(sanitize_title(&text))
}

/// Cleans a model-produced title: first line only, quotes stripped, bounded
/// length.
fn sanitize_title(raw: &str) -> String {
	let mut title: String = raw
		.trim()
		.lines()
		.next()
		.unwrap_or_default()
		.trim_matches(|c| c == '"' || c == '\'')
		.trim()
		.chars()
		.take(TITLE_MAX_CHARS)
		.collect();
	if title.is_empty() {
		title = fallback_title(raw);
	}
	title
}

/// Truncated first words of the message, for when the compacting model is not
/// configured or fails.
fn fallback_title(first_message: &str) -> String {
	let words = first_message.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
	words.chars().take(TITLE_MAX_CHARS).collect()
}

/// Per-conversation tool workspace: `{data_dir}/{user}/workspaces/{conversation}`.
/// Every tool is scoped to it.
fn workspace_dir(
	data_dir: &DataDir,
	user_id: Uuid,
	conversation_id: ConversationId,
) -> Result<ConversationPath> {
	filesystem::safe_path(data_dir.as_str(), &format!("{user_id}/workspaces/{conversation_id}"))
		.map(ConversationPath::from)
}

fn ensure_workspace(path: &ConversationPath) -> Result<()> {
	filesystem::create_dir(path.as_ref())
}

fn persist_assistant_reply(
	db: &Database,
	conversation_id: ConversationId,
	round: usize,
	accumulated: &str,
	tool_calls_json: Option<&str>,
) {
	if accumulated.trim().is_empty() && tool_calls_json.is_none() {
		return;
	}
	match Message::try_new_assistant_tool_calls(
		conversation_id,
		accumulated.to_string(),
		tool_calls_json.unwrap_or("[]").to_string(),
	) {
		Ok(message) => {
			if let Err(e) = insert_message(db, &message) {
				tracing::error!("persist assistant reply (round {round}): {e}");
			}
		},
		Err(e) => tracing::error!("build assistant reply (round {round}): {e}"),
	}
}
