//! Cross-chat search and read types: what one search returns and how many
//! messages a bounded read may fetch.

use crate::{
	Error, Result,
	core::models::{
		artifact::artifacts::ArtifactId,
		chat::{
			conversations::{ConversationId, Title},
			groups::GroupId,
		},
		project::projects::ProjectId,
	},
	newtype,
	repository::row::{row_datetime, row_uuid, row_uuid_opt},
};
use chrono::{DateTime, Utc};

/// Max characters accepted in a `chat_search` query.
const SEARCH_QUERY_MAX_CHARS: usize = 200;
/// Max characters of a conversation's last response kept as the search result
/// snippet.
const SEARCH_SNIPPET_MAX_CHARS: usize = 280;
/// Most recent messages `chat_read` returns by default, and at most.
pub const READ_DEFAULT_LIMIT: usize = 10;
pub const READ_MAX_LIMIT: usize = 20;

newtype!(
	/// A `chat_search` query: trimmed, non-empty, bounded. Construction is the
	/// validation.
	ChatSearchQuery(String),
	derive(Eq)
);

impl ChatSearchQuery {
	pub fn try_new(raw: &str) -> Result<Self> {
		let query = raw.trim();
		if query.is_empty() {
			return Err(Error::Chat("chat search query must not be empty".to_string()));
		}
		if query.chars().count() > SEARCH_QUERY_MAX_CHARS {
			return Err(Error::Chat(format!(
				"chat search query too long (max {SEARCH_QUERY_MAX_CHARS} characters)"
			)));
		}
		Ok(Self(query.to_string()))
	}
}

newtype!(
	/// A short, single-line description of a conversation's last assistant
	/// response, used as the search result's snippet.
	ChatSearchSnippet(String),
	derive(Eq)
);

impl ChatSearchSnippet {
	/// Normalizes whitespace and truncates at the character cap. An empty
	/// response stays empty.
	pub fn from_response(raw: &str) -> Self {
		let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
		let count = collapsed.chars().count();
		let mut snippet: String = collapsed.chars().take(SEARCH_SNIPPET_MAX_CHARS).collect();
		if count > SEARCH_SNIPPET_MAX_CHARS {
			snippet.push('…');
		}
		Self(snippet)
	}

	pub fn is_empty(&self) -> bool {
		self.0.is_empty()
	}
}

newtype!(
	/// Number of most-recent messages a `chat_read` returns (1..=READ_MAX_LIMIT).
	ChatReadLimit(usize),
	derive(Copy, Eq)
);

impl ChatReadLimit {
	pub fn try_new(value: usize) -> Result<Self> {
		if value == 0 {
			return Err(Error::Chat("chat read limit must be greater than zero".to_string()));
		}
		if value > READ_MAX_LIMIT {
			return Err(Error::Chat(format!(
				"chat read limit too large (max {READ_MAX_LIMIT} messages)"
			)));
		}
		Ok(Self(value))
	}

	pub const fn value(self) -> usize {
		self.0
	}
}

newtype!(
	/// Whether `chat_search` only matches chats linked to the current artifact.
	ArtifactOnly(bool),
	derive(Copy)
);

impl ArtifactOnly {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn value(self) -> bool {
		self.0
	}
}

/// One conversation a `chat_search` matched: identity, title, last activity,
/// the snippet of its last assistant response, and its artifact/project/group
/// links so the caller can mark chats related to the current one.
#[derive(Debug, Clone)]
pub struct ChatSearchResult {
	pub id: ConversationId,
	pub title: Option<Title>,
	pub updated_at: DateTime<Utc>,
	pub snippet: ChatSearchSnippet,
	pub artifact_id: Option<ArtifactId>,
	pub project_id: Option<ProjectId>,
	pub group_id: Option<GroupId>,
}

impl TryFrom<&rusqlite::Row<'_>> for ChatSearchResult {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		let last_response: Option<String> = row.get("last_response")?;
		Ok(ChatSearchResult {
			id: row_uuid(row, "id")?.into(),
			// the insert writes "" for an untitled conversation: empty stays None
			title: row
				.get::<_, Option<String>>("title")?
				.filter(|t| !t.trim().is_empty())
				.map(|t| Title::try_new(&t))
				.transpose()?,
			updated_at: row_datetime(row, "updated_at")?,
			snippet: ChatSearchSnippet::from_response(last_response.as_deref().unwrap_or("")),
			artifact_id: row_uuid_opt(row, "artifact_id")?.map(ArtifactId::from),
			project_id: row_uuid_opt(row, "project_id")?.map(ProjectId::from),
			group_id: row_uuid_opt(row, "group_id")?.map(GroupId::from),
		})
	}
}
