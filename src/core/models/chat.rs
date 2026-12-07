use crate::{Error, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// --- ID aliases ---

pub type ConversationId = Uuid;
pub type ChatMessageId = Uuid;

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
	pub user_id: Uuid,
	pub title: Option<String>,
	pub provider: String,
	pub model: String,
	/// Reasoning effort; `None` = the provider's default.
	pub effort: Option<crate::services::providers::Effort>,
	pub created_at: DateTime<Utc>,
	pub updated_at: DateTime<Utc>,
}

/// One stored message. `tool_calls_json` (assistant) and `tool_call_id` (tool)
/// carry the tool-call round-trip; see providers::ChatMessage for the
/// provider-facing shape.
#[derive(Clone, Serialize, Deserialize)]
pub struct Message {
	pub id: ChatMessageId,
	pub conversation_id: ConversationId,
	pub role: ChatRole,
	pub content: String,
	pub tool_call_id: Option<String>,
	pub tool_calls_json: Option<String>,
	pub created_at: DateTime<Utc>,
}

// --- Construction (validation lives here, not in handlers) ---

impl Conversation {
	pub fn try_new(
		user_id: Uuid,
		title: Option<String>,
		provider: String,
		model: String,
		effort: Option<crate::services::providers::Effort>,
	) -> Result<Self> {
		if provider.trim().is_empty() {
			return Err(Error::Chat("provider must not be empty".to_string()));
		}
		if model.trim().is_empty() {
			return Err(Error::Chat("model must not be empty".to_string()));
		}
		if let Some(t) = &title
			&& t.trim().is_empty()
		{
			return Err(Error::Chat("title must not be empty".to_string()));
		}

		let now = Utc::now();

		Ok(Self {
			id: Uuid::new_v4(),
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
		Self::try_new(conversation_id, role, content, None, None)
	}

	/// Assistant message that requests tool calls; `tool_calls_json` is the
	/// raw JSON array `[{id, name, arguments_json}]` as the model produced it.
	pub fn try_new_assistant_tool_calls(
		conversation_id: ConversationId,
		content: String,
		tool_calls_json: String,
	) -> Result<Self> {
		Self::try_new(conversation_id, ChatRole::Assistant, content, None, Some(tool_calls_json))
	}

	/// Tool result message answering the call with `tool_call_id`.
	pub fn try_new_tool_response(
		conversation_id: ConversationId,
		tool_call_id: String,
		content: String,
	) -> Result<Self> {
		Self::try_new(conversation_id, ChatRole::Tool, content, Some(tool_call_id), None)
	}

	fn try_new(
		conversation_id: ConversationId,
		role: ChatRole,
		content: String,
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
			id: Uuid::new_v4(),
			conversation_id,
			role,
			content,
			tool_call_id,
			tool_calls_json,
			created_at: Utc::now(),
		})
	}
}

// --- Row decoding ---
//
// SQL lives in repository/schemas.rs; these impls decode its SELECT rows.

fn row_datetime(row: &rusqlite::Row<'_>, col: &str) -> Result<DateTime<Utc>> {
	DateTime::parse_from_rfc3339(row.get::<_, String>(col)?.as_str())
		.map(|dt| dt.with_timezone(&Utc))
		.map_err(|e| Error::Database(format!("invalid timestamp in column `{col}`: {e}")))
}

fn row_uuid(row: &rusqlite::Row<'_>, col: &str) -> Result<Uuid> {
	Uuid::parse_str(row.get::<_, String>(col)?.as_str())
		.map_err(|e| Error::Database(format!("invalid uuid in column `{col}`: {e}")))
}

impl TryFrom<&rusqlite::Row<'_>> for Conversation {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Conversation {
			id: row_uuid(row, "id")?,
			user_id: row_uuid(row, "user_id")?,
			title: row.get("title")?,
			provider: row.get("provider")?,
			model: row.get("model")?,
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
			id: row_uuid(row, "id")?,
			conversation_id: row_uuid(row, "conversation_id")?,
			role: row.get::<_, String>("role")?.parse()?,
			content: row.get("content")?,
			tool_call_id: row.get("tool_call_id")?,
			tool_calls_json: row.get("tool_calls_json")?,
			created_at: row_datetime(row, "created_at")?,
		})
	}
}
