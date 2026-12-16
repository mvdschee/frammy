//! Chat: the conversation, message, and attachment types.

use crate::{
	Error, Result,
	core::models::{
		auth::{UserId, row_datetime, row_uuid},
		providers::{Effort, ProviderId},
		settings::AllowedModel,
		usage::{CachedTokens, CompletionTokens, CostUsd, PromptTokens},
	},
	id_newtype,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// --- IDs ---
// Distinct newtypes over Uuid (see `id_newtype!`): the compiler rejects an id
// used where a different id kind is expected. They deref to Uuid and
// serialize as their string.

id_newtype!(
	/// One conversation's id.
	ConversationId
);

id_newtype!(
	/// One message's row id.
	ChatMessageId
);

id_newtype!(
	/// One attachment's id; also the base of the stored file's name under the
	/// conversation's workspace attachments dir.
	///
	/// # Pending vs sent
	///
	/// An attachment id alone does not carry a "pending" or "sent" distinction.
	/// That distinction is enforced by the SQL layer: only sent messages have rows
	/// in the `message_attachments` table, so a pending upload (one that exists on
	/// disk but has not been linked to a message yet) will never be served by
	/// `load_attachment`, which joins through the message table.
	AttachmentId
);

/// The media types an attachment may carry: the formats the upload pipeline
/// can produce or pass through, and that browsers render and the models
/// accept. Anything else is not stored. Byte-sniffing lives in
/// `services/image_processing`; this enum is the stored/wire form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaType {
	Jpeg,
	Png,
	Gif,
	Webp,
	Bmp,
	Tiff,
}

impl MediaType {
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Jpeg => "image/jpeg",
			Self::Png => "image/png",
			Self::Gif => "image/gif",
			Self::Webp => "image/webp",
			Self::Bmp => "image/bmp",
			Self::Tiff => "image/tiff",
		}
	}

	/// Canonical file-name extension, used for the stored attachment file.
	pub fn ext(&self) -> &'static str {
		match self {
			Self::Jpeg => "jpg",
			Self::Png => "png",
			Self::Gif => "gif",
			Self::Webp => "webp",
			Self::Bmp => "bmp",
			Self::Tiff => "tiff",
		}
	}

	/// Parses the stored `media_type` column text (the `as_str` form).
	pub fn parse(s: &str) -> Option<Self> {
		match s {
			"image/jpeg" => Some(Self::Jpeg),
			"image/png" => Some(Self::Png),
			"image/gif" => Some(Self::Gif),
			"image/webp" => Some(Self::Webp),
			"image/bmp" => Some(Self::Bmp),
			"image/tiff" => Some(Self::Tiff),
			_ => None,
		}
	}
}

// --- Role ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
	System,
	User,
	Assistant,
	/// Result of a tool call from the previous assistant turn.
	Tool,
}

impl ChatRole {
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::System => "system",
			Self::User => "user",
			Self::Assistant => "assistant",
			Self::Tool => "tool",
		}
	}
}

impl std::str::FromStr for ChatRole {
	type Err = Error;

	fn from_str(s: &str) -> Result<Self> {
		match s {
			"system" => Ok(Self::System),
			"user" => Ok(Self::User),
			"assistant" => Ok(Self::Assistant),
			"tool" => Ok(Self::Tool),
			_ => Err(Error::Chat(format!("invalid message role: {s}"))),
		}
	}
}

// --- Domain structs ---

/// One conversation. `provider` + `model` are the per-conversation selection,
/// persisted so a reopen continues with the same model.
#[derive(Clone, Serialize, Deserialize)]
pub struct Conversation {
	pub id: ConversationId,
	pub user_id: UserId,
	pub title: Option<String>,
	pub provider: ProviderId,
	pub model: AllowedModel,
	/// Reasoning effort; `None` = the provider's default.
	pub effort: Option<Effort>,
	pub created_at: DateTime<Utc>,
	pub updated_at: DateTime<Utc>,
}

/// One stored message. `tool_calls_json` (assistant) and `tool_call_id` (tool)
/// carry the tool-call round-trip; see providers::ChatMessage for the
/// provider-facing shape. `reasoning` (assistant) keeps the thinking text
/// streamed before the reply, so the client can show it after the fact.
/// `attachments` is filled in by the query layer (handlers attach rows from
/// the message_attachments table); row decoding starts it empty.
#[derive(Clone, Serialize, Deserialize)]
pub struct Message {
	pub id: ChatMessageId,
	pub conversation_id: ConversationId,
	pub role: ChatRole,
	pub content: String,
	#[serde(default)]
	pub reasoning: String,
	pub tool_call_id: Option<String>,
	pub tool_calls_json: Option<String>,
	pub created_at: DateTime<Utc>,
	/// Usage reported for this assistant round, frozen at save time. Null on
	/// non-assistant rows and on streams that carried no usage object.
	#[serde(default)]
	pub prompt_tokens: Option<PromptTokens>,
	#[serde(default)]
	pub completion_tokens: Option<CompletionTokens>,
	#[serde(default)]
	pub cached_tokens: Option<CachedTokens>,
	#[serde(default)]
	pub cost_usd: Option<CostUsd>,
	#[serde(default)]
	pub attachments: Vec<MessageAttachment>,
}

/// One image attached to a message. `id` is also the stored file's name
/// (with the media type's extension) in the conversation's workspace;
/// `size` is the stored byte count.
#[derive(Clone, Serialize, Deserialize)]
pub struct MessageAttachment {
	pub message_id: ChatMessageId,
	pub id: AttachmentId,
	pub user_id: UserId,
	pub conversation_id: ConversationId,
	pub size: u64,
	pub media_type: MediaType,
	pub created_at: DateTime<Utc>,
}

impl MessageAttachment {
	pub fn try_new(
		message_id: ChatMessageId,
		id: AttachmentId,
		user_id: UserId,
		conversation_id: ConversationId,
		size: u64,
		media_type: MediaType,
	) -> Result<Self> {
		Ok(Self {
			message_id,
			id,
			user_id,
			conversation_id,
			size,
			media_type,
			created_at: Utc::now(),
		})
	}
}

// --- Construction (validation lives here, not in handlers) ---

impl Conversation {
	pub fn try_new(
		user_id: UserId,
		title: Option<String>,
		provider: ProviderId,
		model: AllowedModel,
		effort: Option<Effort>,
	) -> Result<Self> {
		if let Some(t) = &title
			&& t.trim().is_empty()
		{
			return Err(Error::Chat("title must not be empty".to_string()));
		}

		let now = Utc::now();

		Ok(Self {
			id: ConversationId::new(),
			user_id,
			title,
			provider,
			model,
			effort,
			created_at: now,
			updated_at: now,
		})
	}
}

impl Message {
	/// Plain text message (system/user/assistant without tool calls).
	pub fn try_new_text(
		conversation_id: ConversationId,
		role: ChatRole,
		content: String,
	) -> Result<Self> {
		Self::try_new(conversation_id, role, content, String::new(), None, None)
	}

	/// Assistant message with the reasoning (thinking) text that preceded it.
	pub fn try_new_assistant(
		conversation_id: ConversationId,
		content: String,
		reasoning: String,
	) -> Result<Self> {
		Self::try_new(conversation_id, ChatRole::Assistant, content, reasoning, None, None)
	}

	/// Assistant message that requests tool calls; `tool_calls_json` is the
	/// raw JSON array `[{id, name, arguments_json}]` as the model produced it.
	pub fn try_new_assistant_tool_calls(
		conversation_id: ConversationId,
		content: String,
		reasoning: String,
		tool_calls_json: String,
	) -> Result<Self> {
		Self::try_new(
			conversation_id,
			ChatRole::Assistant,
			content,
			reasoning,
			None,
			Some(tool_calls_json),
		)
	}

	/// Tool result message answering the call with `tool_call_id`.
	pub fn try_new_tool_response(
		conversation_id: ConversationId,
		tool_call_id: String,
		content: String,
	) -> Result<Self> {
		Self::try_new(
			conversation_id,
			ChatRole::Tool,
			content,
			String::new(),
			Some(tool_call_id),
			None,
		)
	}

	fn try_new(
		conversation_id: ConversationId,
		role: ChatRole,
		content: String,
		reasoning: String,
		tool_call_id: Option<String>,
		tool_calls_json: Option<String>,
	) -> Result<Self> {
		match role {
			ChatRole::Tool if tool_call_id.is_none() => {
				return Err(Error::Chat("tool message requires tool_call_id".to_string()));
			},
			ChatRole::Assistant if tool_calls_json.is_some() => {}, // tool-call round
			ChatRole::Assistant if !tool_call_id.is_none() => {
				return Err(Error::Chat("assistant message cannot have tool_call_id".to_string()));
			},
			ChatRole::Tool | ChatRole::Assistant => {}, // plain variant, checked above
			ChatRole::System | ChatRole::User => {
				if tool_call_id.is_some() || tool_calls_json.is_some() {
					return Err(Error::Chat(format!(
						"{} message cannot carry tool-call data",
						role.as_str()
					)));
				}
			},
		}

		Ok(Self {
			id: ChatMessageId::new(),
			conversation_id,
			role,
			content,
			reasoning,
			tool_call_id,
			tool_calls_json,
			created_at: Utc::now(),
			prompt_tokens: None,
			completion_tokens: None,
			cached_tokens: None,
			cost_usd: None,
			attachments: Vec::new(),
		})
	}
}

// --- Request payloads ---

#[derive(Debug, Clone, Deserialize)]
pub struct CreateConversationPayload {
	pub title: Option<String>,
	pub provider: ProviderId,
	pub model: AllowedModel,
	/// Reasoning effort; absent or null = provider default.
	pub effort: Option<Effort>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateConversationPayload {
	pub title: Option<String>,
	pub provider: Option<ProviderId>,
	pub model: Option<AllowedModel>,
	/// Double option: absent = leave unchanged, null = clear to provider
	/// default, a value = set it.
	pub effort: Option<Option<Effort>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SendMessagePayload {
	pub content: String,
	/// Uploaded images (by their upload id) riding along this message.
	pub attachments: Option<Vec<AttachmentInput>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AttachmentInput {
	pub id: AttachmentId,
}

// --- Row decoding ---
//
// SQL lives in repository/schemas.rs; this impl decodes its SELECT rows.

impl TryFrom<&rusqlite::Row<'_>> for Conversation {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Conversation {
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			title: row.get("title")?,
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
			effort: row.get::<_, Option<String>>("effort")?.map(|s| s.parse()).transpose()?,
			created_at: row_datetime(row, "created_at")?,
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for Message {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Message {
			id: row_uuid(row, "id")?.into(),
			conversation_id: row_uuid(row, "conversation_id")?.into(),
			role: row.get::<_, String>("role")?.parse()?,
			content: row.get("content")?,
			reasoning: row.get("reasoning")?,
			tool_call_id: row.get("tool_call_id")?,
			tool_calls_json: row.get("tool_calls_json")?,
			created_at: row_datetime(row, "created_at")?,
			prompt_tokens: row
				.get::<_, Option<i64>>("prompt_tokens")?
				.map(|v| PromptTokens::new(v.max(0) as u64)),
			completion_tokens: row
				.get::<_, Option<i64>>("completion_tokens")?
				.map(|v| CompletionTokens::new(v.max(0) as u64)),
			cached_tokens: row
				.get::<_, Option<i64>>("cached_tokens")?
				.map(|v| CachedTokens::new(v.max(0) as u64)),
			cost_usd: row.get::<_, Option<f64>>("cost_usd")?.map(CostUsd::try_new).transpose()?,
			attachments: Vec::new(),
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for MessageAttachment {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		let size: i64 = row.get("size")?;
		Ok(MessageAttachment {
			message_id: row_uuid(row, "message_id")?.into(),
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			conversation_id: row_uuid(row, "conversation_id")?.into(),
			size: size.max(0) as u64,
			media_type: MediaType::parse(&row.get::<_, String>("media_type")?).ok_or_else(
				|| Error::Database("invalid media_type in attachment row".to_string()),
			)?,
			created_at: row_datetime(row, "created_at")?,
		})
	}
}
