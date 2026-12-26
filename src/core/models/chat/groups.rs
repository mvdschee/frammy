//! Chat groups: named sidebar folders of chats. A group carries no shared
//! context or files — it only organizes conversations in the sidebar.

use crate::{
	Error, Result,
	core::models::{TITLE_MAX_CHARS, auth::UserId},
	id_newtype, newtype,
	repository::row::{row_datetime, row_uuid},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

id_newtype!(
	/// One chat group's id.
	GroupId
);

newtype!(
	/// A group name: trimmed, non-empty, bounded. Construction is the
	/// validation — creates and renames both go through `try_new`.
	GroupName(String),
	derive(Serialize, Eq)
);

impl GroupName {
	pub fn try_new(raw: &str) -> Result<Self> {
		let name = raw.trim();
		if name.is_empty() {
			return Err(Error::Chat("group name must not be empty".to_string()));
		}
		if name.chars().count() > TITLE_MAX_CHARS {
			return Err(Error::Chat(format!(
				"group name must not exceed {TITLE_MAX_CHARS} characters"
			)));
		}
		Ok(Self(name.to_string()))
	}
}

impl<'de> Deserialize<'de> for GroupName {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		GroupName::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- Domain structs ---

/// One chat group: a named sidebar collection of chats.
#[derive(Debug, Clone, Serialize)]
pub struct Group {
	pub id: GroupId,
	pub user_id: UserId,
	pub name: GroupName,
	pub created_at: DateTime<Utc>,
	pub updated_at: DateTime<Utc>,
}

impl Group {
	/// `name` arrives validated; the id and timestamps are minted here.
	pub fn try_new(user_id: UserId, name: GroupName) -> Result<Self> {
		let now = Utc::now();
		Ok(Self {
			id: GroupId::new(),
			user_id,
			name,
			created_at: now,
			updated_at: now,
		})
	}
}

// --- Request payloads ---

/// Raw request shape for creating a group.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateGroupPayload {
	pub name: GroupName,
}

/// Raw request shape for renaming a group.
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateGroupPayload {
	pub name: GroupName,
}

// --- Row decoding ---

impl TryFrom<&rusqlite::Row<'_>> for Group {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Group {
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			name: GroupName::try_new(&row.get::<_, String>("name")?)?,
			created_at: row_datetime(row, "created_at")?,
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

#[cfg(test)]
#[path = "groups.test.rs"]
mod tests;
