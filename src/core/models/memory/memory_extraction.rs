//! Memory extraction: the per-conversation cursor the background job advances,
//! the per-account run bookkeeping and the per-file compaction bookkeeping.

use crate::{
	Error, Result,
	core::models::{
		auth::{Email, UserId},
		chat::conversations::{ChatMessageId, ConversationId},
	},
	newtype,
	repository::row::{row_datetime, row_uuid},
};
use chrono::{DateTime, Utc};
use serde::Serialize;

/// The extraction cursor for one conversation: the last message id folded
/// into the account's memory files, plus its created_at so the "messages
/// after the cursor" query needs no rowid. Only advanced after a successful
/// run, so a failure retries tomorrow over the same window.
#[derive(Debug, Clone)]
pub struct MemoryProgress {
	pub conversation_id: ConversationId,
	pub user_id: UserId,
	pub last_message_id: ChatMessageId,
	pub last_message_created_at: DateTime<Utc>,
	pub updated_at: DateTime<Utc>,
}

impl TryFrom<&rusqlite::Row<'_>> for MemoryProgress {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(MemoryProgress {
			conversation_id: row_uuid(row, "conversation_id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			last_message_id: row_uuid(row, "last_message_id")?.into(),
			last_message_created_at: row_datetime(row, "last_message_created_at")?,
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

/// One account's memory-extraction bookkeeping: when the job last ran and
/// last succeeded. A failed run records the attempt only, so the due rule
/// ("skip today, try again tomorrow") holds.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryRun {
	pub last_success_at: Option<DateTime<Utc>>,
	pub last_attempt_at: DateTime<Utc>,
	pub last_error: Option<String>,
}

impl TryFrom<&rusqlite::Row<'_>> for MemoryRun {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(MemoryRun {
			last_success_at: row
				.get::<_, Option<String>>("last_success_at")?
				.map(|raw| row_datetime_value(&raw))
				.transpose()?,
			last_attempt_at: row_datetime_value(&row.get::<_, String>("last_attempt_at")?)?,
			last_error: row.get("last_error")?,
		})
	}
}

/// RFC-3339 timestamp out of an already-fetched string (the run row's
/// nullable success column decodes through the same path as row_datetime).
fn row_datetime_value(raw: &str) -> Result<DateTime<Utc>> {
	DateTime::parse_from_rfc3339(raw)
		.map(|dt| dt.with_timezone(&Utc))
		.map_err(|e| Error::Database(format!("invalid timestamp in memory run: {e}")))
}

/// One memory file's compaction bookkeeping: when the compaction round last
/// rewrote it, its byte size then and how often it was compacted. A file is
/// compacted again only when it grew past `last_size` or the weekly repeat
/// window elapsed.
#[derive(Debug, Clone)]
pub struct MemoryCompaction {
	pub user_id: UserId,
	/// Deliberately raw: a stored tree path read back to match against the
	/// listed files' `MemoryPath`s, never constructed from user input.
	pub path: String,
	pub last_compacted_at: DateTime<Utc>,
	pub last_size: usize,
	pub compact_count: usize,
}

impl TryFrom<&rusqlite::Row<'_>> for MemoryCompaction {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(MemoryCompaction {
			user_id: row_uuid(row, "user_id")?.into(),
			path: row.get("path")?,
			last_compacted_at: row_datetime(row, "last_compacted_at")?,
			last_size: row.get::<_, i64>("last_size")?.max(0) as usize,
			compact_count: row.get::<_, i64>("compact_count")?.max(0) as usize,
		})
	}
}

/// The settings status line for the memory job: when it last ran and last
/// succeeded, and why the last attempt failed. All `None` when it has never
/// run.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryRunStatus {
	pub last_success_at: Option<DateTime<Utc>>,
	pub last_attempt_at: Option<DateTime<Utc>>,
	pub last_error: Option<String>,
}

/// Whether a memory extraction pass is in flight right now, for the admin
/// status response. Distinct from every other bool: a swap does not compile.
newtype!(RunActive(bool), derive(Serialize, Copy));

impl RunActive {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}
}

/// One account's row in the admin's background-memory status list: the
/// account's id and email plus its run bookkeeping (all `None` when it never
/// ran).
#[derive(Debug, Clone, Serialize)]
pub struct AdminMemoryRun {
	pub user_id: UserId,
	pub email: Email,
	pub last_success_at: Option<DateTime<Utc>>,
	pub last_attempt_at: Option<DateTime<Utc>>,
	pub last_error: Option<String>,
}

impl TryFrom<&rusqlite::Row<'_>> for AdminMemoryRun {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(AdminMemoryRun {
			user_id: row_uuid(row, "id")?.into(),
			email: row.get::<_, String>("email")?.parse()?,
			last_success_at: row
				.get::<_, Option<String>>("last_success_at")?
				.map(|raw| row_datetime_value(&raw))
				.transpose()?,
			last_attempt_at: row
				.get::<_, Option<String>>("last_attempt_at")?
				.map(|raw| row_datetime_value(&raw))
				.transpose()?,
			last_error: row.get("last_error")?,
		})
	}
}

/// The admin status response: whether a pass is running and every account's
/// bookkeeping.
#[derive(Debug, Clone, Serialize)]
pub struct AdminMemoryRuns {
	pub running: RunActive,
	pub accounts: Vec<AdminMemoryRun>,
}
