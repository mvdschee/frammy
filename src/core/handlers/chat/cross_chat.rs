//! Cross-chat tools: search the account's other conversations by title and
//! last assistant response, and read a bounded transcript of one.

use super::conversations::{attach_rows, load_owned_conversation};
use crate::{
	Error, Result,
	core::models::{
		artifact::artifacts::ArtifactId,
		auth::UserId,
		chat::{
			compaction::Compaction,
			conversations::{ChatRole, ConversationId, Message},
			groups::GroupId,
			search::{ArtifactOnly, ChatReadLimit, ChatSearchQuery, ChatSearchResult},
		},
		project::projects::ProjectId,
	},
	repository::{
		db::{Database, DbValue},
		schemas::{
			COMPACTIONS_LATEST_BY_CONVERSATION, CONVERSATIONS_SEARCH_BY_USER,
			MESSAGES_LIST_BY_CONVERSATION,
		},
	},
	services::providers::ToolCall,
};

/// Max results one `chat_search` returns, so the result stays out of the
/// context budget.
pub const CHAT_SEARCH_MAX_RESULTS: usize = 8;
/// Max characters of one message body in a `chat_read` transcript.
const CHAT_READ_BODY_MAX_CHARS: usize = 1500;

/// Searches the account's live conversations: matches the query in the title
/// or the last non-empty assistant response; chats linked to the current
/// artifact first, then chats in the current project and group, then newest
/// activity. Another user's or soft-deleted chats never appear.
pub fn search_conversations(
	db: &Database,
	user_id: UserId,
	current_artifact: Option<ArtifactId>,
	current_project: Option<ProjectId>,
	current_group: Option<GroupId>,
	query: &ChatSearchQuery,
	artifact_only: ArtifactOnly,
) -> Result<Vec<ChatSearchResult>> {
	if artifact_only.value() && current_artifact.is_none() {
		return Err(Error::Chat(
			"artifact_only requires this chat to be linked to an artifact".to_string(),
		));
	}

	let current_artifact = current_artifact.map(|id| id.to_string()).unwrap_or_default();
	let current_project = current_project.map(|id| id.to_string()).unwrap_or_default();
	let current_group = current_group.map(|id| id.to_string()).unwrap_or_default();
	db.get_records(
		CONVERSATIONS_SEARCH_BY_USER,
		vec![
			DbValue::Text(user_id.to_string()),
			DbValue::Text(like_pattern(query.as_str())),
			DbValue::Text(current_artifact),
			DbValue::Integer(CHAT_SEARCH_MAX_RESULTS as i64),
			DbValue::Integer(i64::from(artifact_only.value())),
			DbValue::Text(current_project),
			DbValue::Text(current_group),
		],
	)
}

/// Reads one owned, live conversation as a bounded transcript: the latest
/// compaction summary when present plus the most recent messages. Tool call
/// names are kept, arguments and reasoning are not, bodies are truncated.
/// Another user's or soft-deleted conversation reads as not found.
///
/// This function does not exclude private conversations on purpose: a
/// private chat must stay readable from itself, and the current-conversation
/// context only exists at the tool boundary — `chat_tools::chat_read` holds
/// the refusal. Any future caller has to make the same call. `pub(super)`:
/// the chat module subtree (the tool dispatch and its tests) is the
/// intended and only caller, so an accidental use elsewhere fails to
/// compile.
pub(super) fn read_conversation(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
	limit: ChatReadLimit,
) -> Result<String> {
	let conversation = load_owned_conversation(db, user_id, conversation_id)?;

	let compaction: Option<Compaction> = db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;
	let mut messages: Vec<Message> = db.get_records(
		MESSAGES_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;
	attach_rows(db, user_id, conversation_id, &mut messages)?;

	let total = messages.len();
	let start = total.saturating_sub(limit.value());
	let recent = &messages[start..];

	let mut out = String::new();
	let title = conversation
		.title
		.as_ref()
		.map(|title| title.to_string())
		.unwrap_or_else(|| "(untitled)".to_string());
	out.push_str(&format!(
		"Conversation {}: {} (updated {})\n",
		conversation_id,
		title,
		conversation.updated_at.format("%Y-%m-%d"),
	));
	if let Some(compaction) = &compaction {
		out.push('\n');
		out.push_str(&compaction.summary_block());
		out.push('\n');
	}
	if total == 0 {
		out.push_str("\n(no messages)\n");
		return Ok(out);
	}
	out.push_str(&format!("\n## Recent messages (last {} of {})\n", recent.len(), total));
	for message in recent {
		render_message(&mut out, message);
	}
	Ok(out)
}

fn render_message(out: &mut String, message: &Message) {
	match message.role {
		ChatRole::System => {},
		ChatRole::User => {
			out.push_str("\n[user] ");
			out.push_str(&truncate_body(&message.content));
			out.push('\n');
			for attachment in &message.attachments {
				let name = attachment
					.file_name
					.as_ref()
					.map(|name| format!("{name}, "))
					.unwrap_or_default();
				out.push_str(&format!(
					"  [attachment {} ({}{}, {} bytes)]\n",
					attachment.id,
					name,
					attachment.media_type.as_str(),
					attachment.size.value()
				));
			}
		},
		ChatRole::Assistant => {
			if !message.content.trim().is_empty() {
				out.push_str("\n[assistant] ");
				out.push_str(&truncate_body(&message.content));
				out.push('\n');
			}
			if let Some(json) = &message.tool_calls_json {
				out.push_str(&format!("\n[assistant tools] {}\n", tool_call_names(json)));
			}
		},
		ChatRole::Tool => {
			out.push_str("\n[tool result] ");
			out.push_str(&truncate_body(&message.content));
			out.push('\n');
		},
	}
}

/// Tool-call names only: the transcript shows what was done, not the
/// arguments or results that may contain file contents.
fn tool_call_names(json: &str) -> String {
	match serde_json::from_str::<Vec<ToolCall>>(json) {
		Ok(calls) if !calls.is_empty() => {
			calls.iter().map(|call| call.name.as_str()).collect::<Vec<_>>().join(", ")
		},
		_ => "(unreadable tool calls)".to_string(),
	}
}

fn truncate_body(content: &str) -> String {
	let count = content.chars().count();
	if count <= CHAT_READ_BODY_MAX_CHARS {
		return content.to_string();
	}
	let head: String = content.chars().take(CHAT_READ_BODY_MAX_CHARS).collect();
	format!("{head}\n[…{} characters truncated]", count - CHAT_READ_BODY_MAX_CHARS)
}

/// Builds a SQLite `LIKE` pattern for a literal substring: `%`, `_` and the
/// escape character are escaped so user words cannot turn into wildcards.
fn like_pattern(query: &str) -> String {
	let mut pattern = String::with_capacity(query.len() + 2);
	pattern.push('%');
	for ch in query.chars() {
		if matches!(ch, '%' | '_' | '\\') {
			pattern.push('\\');
		}
		pattern.push(ch);
	}
	pattern.push('%');
	pattern
}

#[cfg(test)]
#[path = "cross_chat.test.rs"]
mod test;
