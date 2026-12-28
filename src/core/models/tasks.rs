//! Background tasks: the names of the periodic jobs that record runs, and
//! the run log row the admin reads back.

use crate::{
	Error, Result,
	core::models::auth::{Email, UserId},
	newtype,
	repository::row::{row_datetime, row_uuid},
};
use chrono::{DateTime, Utc};
use serde::Serialize;

/// Longest run detail we store: ids and counts, never content.
pub const TASK_DETAIL_MAX_CHARS: usize = 200;

/// The periodic jobs that write run rows. The stream sweep has no account
/// and records nothing. Serializes as the stored name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskName {
	Compaction,
	MemoryExtraction,
	Purge,
}

impl TaskName {
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Compaction => "compaction",
			Self::MemoryExtraction => "memory_extraction",
			Self::Purge => "purge",
		}
	}

	pub fn try_parse(raw: &str) -> Result<Self> {
		match raw {
			"compaction" => Ok(Self::Compaction),
			"memory_extraction" => Ok(Self::MemoryExtraction),
			"purge" => Ok(Self::Purge),
			_ => Err(Error::Database("invalid task name".to_string())),
		}
	}
}

/// What one run did, as metadata only (a conversation id, a target kind, a
/// count). `new` is the only way in and caps the value, so a long label
/// cannot bloat the log.
newtype!(TaskDetail(String), derive(Serialize));

impl TaskDetail {
	pub fn new(value: impl Into<String>) -> Self {
		Self(value.into().chars().take(TASK_DETAIL_MAX_CHARS).collect())
	}
}

/// One recorded run: the job, the account it ran for, when, and either the
/// detail of what was done or why it failed (`error` is `None` on success).
#[derive(Debug, Clone, Serialize)]
pub struct TaskRun {
	pub task: TaskName,
	pub user_id: UserId,
	pub email: Email,
	pub ran_at: DateTime<Utc>,
	pub detail: Option<TaskDetail>,
	pub error: Option<String>,
}

impl TryFrom<&rusqlite::Row<'_>> for TaskRun {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(TaskRun {
			task: TaskName::try_parse(&row.get::<_, String>("task")?)?,
			user_id: row_uuid(row, "user_id")?.into(),
			email: row.get::<_, String>("email")?.parse()?,
			ran_at: row_datetime(row, "ran_at")?,
			detail: row.get::<_, Option<String>>("detail")?.map(TaskDetail::new).or(None),
			error: row.get("error")?,
		})
	}
}

/// One job's last tick, kept in memory since the process started (a restart
/// resets it). Shows a job is alive even when it recorded no per-account
/// run. `name` is deliberately raw: the `BackgroundJob` name the log lines
/// carry.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TaskTick {
	pub name: &'static str,
	pub last_started_at: Option<DateTime<Utc>>,
	pub last_finished_at: Option<DateTime<Utc>>,
	pub last_error: Option<String>,
}

/// The admin response: every job's last tick and the newest per-account
/// runs, newest first.
#[derive(Debug, Clone, Serialize)]
pub struct AdminTaskRuns {
	pub ticks: Vec<TaskTick>,
	pub runs: Vec<TaskRun>,
}
