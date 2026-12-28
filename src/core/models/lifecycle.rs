//! Deletion lifecycle: durable purge jobs and their deletion generation.

use crate::{
	Error, Result,
	core::models::{
		artifact::artifacts::ArtifactId, auth::UserId, chat::conversations::ConversationId,
		project::projects::ProjectId,
	},
	newtype,
	repository::row::{row_datetime, row_uuid},
};
use chrono::{DateTime, Utc};
use uuid::Uuid;

newtype!(
	/// Opaque token for one deletion generation. Every enqueue mints a fresh
	/// value, so a worker from an earlier delete/restore cycle cannot match a
	/// later job or deletion.
	PurgeGeneration(String),
	derive(Eq, Hash)
);

impl PurgeGeneration {
	pub fn new() -> Self {
		Self(Uuid::new_v4().to_string())
	}

	/// Decodes a stored generation; empty values are rejected so a corrupt
	/// row cannot alias another generation.
	pub fn try_new(raw: &str) -> Result<Self> {
		if raw.trim().is_empty() {
			return Err(Error::Database("empty purge generation".to_string()));
		}
		Ok(Self(raw.to_string()))
	}
}

impl Default for PurgeGeneration {
	fn default() -> Self {
		Self::new()
	}
}

/// What a purge job targets: a soft-deleted conversation or artifact whose row
/// and folder are reclaimed together, or a deleted project's folder (the row
/// itself is removed at delete time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurgeTarget {
	Conversation(ConversationId),
	Artifact(ArtifactId),
	Project(ProjectId),
}

impl PurgeTarget {
	pub const fn kind(self) -> &'static str {
		match self {
			Self::Conversation(_) => "conversation",
			Self::Artifact(_) => "artifact",
			Self::Project(_) => "project",
		}
	}

	pub fn id(self) -> String {
		match self {
			Self::Conversation(id) => id.to_string(),
			Self::Artifact(id) => id.to_string(),
			Self::Project(id) => id.to_string(),
		}
	}

	fn try_parse(kind: &str, id: &str) -> Result<Self> {
		match kind {
			"conversation" => Ok(Self::Conversation(
				ConversationId::parse(id)
					.map_err(|_| Error::Database("invalid purge target id".to_string()))?,
			)),
			"artifact" => Ok(Self::Artifact(
				ArtifactId::parse(id)
					.map_err(|_| Error::Database("invalid purge target id".to_string()))?,
			)),
			"project" => Ok(Self::Project(
				ProjectId::parse(id)
					.map_err(|_| Error::Database("invalid purge target id".to_string()))?,
			)),
			_ => Err(Error::Database("invalid purge target kind".to_string())),
		}
	}
}

/// Purge job state. `Pending` is cancellable by a restore; once claimed into
/// `Purging` the target cannot be resurrected and retries continue from there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurgeState {
	Pending,
	Purging,
	Cancelled,
}

impl PurgeState {
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Pending => "pending",
			Self::Purging => "purging",
			Self::Cancelled => "cancelled",
		}
	}

	fn try_parse(raw: &str) -> Result<Self> {
		match raw {
			"pending" => Ok(Self::Pending),
			"purging" => Ok(Self::Purging),
			"cancelled" => Ok(Self::Cancelled),
			_ => Err(Error::Database("invalid purge job state".to_string())),
		}
	}
}

/// One durable purge job row.
#[derive(Debug, Clone)]
pub struct PurgeJob {
	pub target: PurgeTarget,
	pub user_id: UserId,
	pub generation: PurgeGeneration,
	pub state: PurgeState,
	pub attempts: u32,
	pub last_error: Option<String>,
	pub created_at: DateTime<Utc>,
	pub started_at: Option<DateTime<Utc>>,
	pub updated_at: DateTime<Utc>,
}

impl TryFrom<&rusqlite::Row<'_>> for PurgeJob {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		let kind: String = row.get("kind")?;
		let target_id: String = row.get("target_id")?;
		let state: String = row.get("state")?;
		let attempts: i64 = row.get("attempts")?;
		let started_at = row
			.get::<_, Option<String>>("started_at")?
			.map(|raw| {
				DateTime::parse_from_rfc3339(&raw)
					.map(|dt| dt.with_timezone(&Utc))
					.map_err(|e| Error::Database(format!("invalid purge started_at: {e}")))
			})
			.transpose()?;
		Ok(PurgeJob {
			target: PurgeTarget::try_parse(&kind, &target_id)?,
			user_id: row_uuid(row, "user_id")?.into(),
			generation: PurgeGeneration::try_new(&row.get::<_, String>("generation")?)?,
			state: PurgeState::try_parse(&state)?,
			attempts: u32::try_from(attempts.max(0)).unwrap_or(u32::MAX),
			last_error: row.get("last_error")?,
			created_at: row_datetime(row, "created_at")?,
			started_at,
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}
