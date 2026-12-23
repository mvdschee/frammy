use crate::{
	Error, Result,
	core::models::{TITLE_MAX_CHARS, auth::UserId, chat::conversations::ConversationId},
	id_newtype, newtype,
	repository::row::{row_datetime, row_uuid, row_uuid_opt},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// --- IDs ---

id_newtype!(
	/// One artifact's id; also the name of its folder under
	/// `{data_dir}/{user_id}/artifacts/`.
	ArtifactId
);

// --- Title ---

newtype!(
	/// An artifact title: trimmed, non-empty, bounded. Construction is the
	/// validation — creates and renames both go through `try_new`.
	ArtifactTitle(String),
	derive(Serialize, Eq)
);

impl ArtifactTitle {
	pub fn try_new(raw: &str) -> Result<Self> {
		let title = raw.trim();
		if title.is_empty() {
			return Err(Error::Artifact("title must not be empty".to_string()));
		}
		if title.chars().count() > TITLE_MAX_CHARS {
			return Err(Error::Artifact(format!(
				"title must not exceed {TITLE_MAX_CHARS} characters"
			)));
		}
		Ok(Self(title.to_string()))
	}
}

impl<'de> Deserialize<'de> for ArtifactTitle {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ArtifactTitle::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- Kind ---

/// What an artifact is. v1 only allows `design`; `design_system` and
/// `writing` are reserved for later phases and rejected until then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
	Design,
}

impl ArtifactKind {
	/// Construction is the validation: only the supported kinds parse, so an
	/// unknown kind cannot exist in memory or decode from a row.
	pub fn try_new(raw: &str) -> Result<Self> {
		match raw {
			"design" => Ok(Self::Design),
			_ => Err(Error::Artifact(format!("invalid artifact kind: {raw}"))),
		}
	}

	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Design => "design",
		}
	}
}

impl<'de> Deserialize<'de> for ArtifactKind {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ArtifactKind::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- Domain structs ---

/// One artifact: a working item the user owns. The row is metadata only; the
/// files live in the folder derived from the id.
#[derive(Debug, Clone, Serialize)]
pub struct Artifact {
	pub id: ArtifactId,
	pub user_id: UserId,
	pub title: ArtifactTitle,
	pub kind: ArtifactKind,
	pub created_at: DateTime<Utc>,
	pub updated_at: DateTime<Utc>,
}

impl Artifact {
	/// `title` and `kind` arrive validated; the id and timestamps are minted
	/// here. The folder on disk is derived from `id` and provisioned by the
	/// create handler.
	pub fn try_new(user_id: UserId, title: ArtifactTitle, kind: ArtifactKind) -> Result<Self> {
		let now = Utc::now();

		Ok(Self {
			id: ArtifactId::new(),
			user_id,
			title,
			kind,
			created_at: now,
			updated_at: now,
		})
	}
}

/// One item in the sidebar list: the artifact itself plus the latest linked
/// non-deleted conversation, so a click opens that chat. No linked chat is
/// `None`.
#[derive(Debug, Clone, Serialize)]
pub struct ArtifactListItem {
	#[serde(flatten)]
	pub artifact: Artifact,
	pub latest_conversation_id: Option<ConversationId>,
}

// --- Request payloads ---

/// Raw request shape for creating an artifact.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateArtifactPayload {
	pub title: ArtifactTitle,
	pub kind: ArtifactKind,
}

/// Raw request shape for renaming an artifact.
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateArtifactPayload {
	pub title: ArtifactTitle,
}

// --- Row decoding ---

impl TryFrom<&rusqlite::Row<'_>> for Artifact {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Artifact {
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			title: ArtifactTitle::try_new(&row.get::<_, String>("title")?)?,
			kind: ArtifactKind::try_new(&row.get::<_, String>("kind")?)?,
			created_at: row_datetime(row, "created_at")?,
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for ArtifactListItem {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(ArtifactListItem {
			artifact: Artifact::try_from(row)?,
			latest_conversation_id: row_uuid_opt(row, "latest_conversation_id")?
				.map(ConversationId::from),
		})
	}
}

#[cfg(test)]
#[path = "artifacts.test.rs"]
mod tests;
