//! Projects: shared context containers for chats — a title, a short
//! description, a project system instruction, and a shared working folder.

use crate::{
	Error, Result,
	core::models::{
		TITLE_MAX_CHARS,
		auth::UserId,
		chat::conversations::StoredBytes,
		filesystem::{RelativePath, UploadFileName},
		user_settings::INSTRUCTION_MAX_CHARS,
	},
	id_newtype, newtype,
	repository::row::{row_datetime, row_uuid},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Longest project description shown under the title.
pub const DESCRIPTION_MAX_CHARS: usize = 500;

id_newtype!(
	/// One project's id; also the name of its folder under
	/// `{data_dir}/{user_id}/projects/`.
	ProjectId
);

newtype!(
	/// A project title: trimmed, non-empty, bounded. Construction is the
	/// validation — creates and renames both go through `try_new`.
	ProjectTitle(String),
	derive(Serialize, Eq)
);

impl ProjectTitle {
	pub fn try_new(raw: &str) -> Result<Self> {
		let title = raw.trim();
		if title.is_empty() {
			return Err(Error::Project("title must not be empty".to_string()));
		}
		if title.chars().count() > TITLE_MAX_CHARS {
			return Err(Error::Project(format!(
				"title must not exceed {TITLE_MAX_CHARS} characters"
			)));
		}
		Ok(Self(title.to_string()))
	}
}

impl<'de> Deserialize<'de> for ProjectTitle {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ProjectTitle::try_new(&s).map_err(serde::de::Error::custom)
	}
}

newtype!(
	/// A project description: trimmed, non-empty, bounded.
	ProjectDescription(String),
	derive(Serialize, Eq)
);

impl ProjectDescription {
	pub fn try_new(raw: &str) -> Result<Self> {
		let description = raw.trim();
		if description.is_empty() {
			return Err(Error::Project("description must not be empty".to_string()));
		}
		if description.chars().count() > DESCRIPTION_MAX_CHARS {
			return Err(Error::Project(format!(
				"description must not exceed {DESCRIPTION_MAX_CHARS} characters"
			)));
		}
		Ok(Self(description.to_string()))
	}
}

impl<'de> Deserialize<'de> for ProjectDescription {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ProjectDescription::try_new(&s).map_err(serde::de::Error::custom)
	}
}

newtype!(
	/// A project system instruction, injected into every chat in the project
	/// in addition to the account instruction. Trimmed; bounded by the same
	/// `INSTRUCTION_MAX_CHARS` cap as the account instruction. Distinct from
	/// `SystemInstruction` so the two cannot be swapped.
	ProjectInstruction(String),
	derive(Serialize, Eq)
);

impl ProjectInstruction {
	pub fn try_new(raw: &str) -> Result<Self> {
		let instruction = raw.trim();
		if instruction.is_empty() {
			return Err(Error::Project("instruction must not be empty".to_string()));
		}
		if instruction.chars().count() > INSTRUCTION_MAX_CHARS {
			return Err(Error::Project(format!(
				"instruction must not exceed {INSTRUCTION_MAX_CHARS} characters"
			)));
		}
		Ok(Self(instruction.to_string()))
	}
}

impl<'de> Deserialize<'de> for ProjectInstruction {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ProjectInstruction::try_new(&s).map_err(serde::de::Error::custom)
	}
}

newtype!(
	/// A file name uploaded into a project's shared folder: an
	/// [`UploadFileName`] that is not hidden (project listings skip dot
	/// entries).
	ProjectFileName(UploadFileName)
);

impl ProjectFileName {
	pub fn try_new(raw: &str) -> Result<Self> {
		let name = UploadFileName::try_new(raw)?;
		if name.starts_with('.') {
			return Err(Error::Project("file name must not start with a dot".to_string()));
		}
		Ok(Self(name))
	}

	pub fn as_str(&self) -> &str {
		self.0.as_str()
	}
}

// --- Domain structs ---

/// One project. The row is metadata only; its shared files live in the
/// folder derived from the id.
#[derive(Debug, Clone, Serialize)]
pub struct Project {
	pub id: ProjectId,
	pub user_id: UserId,
	pub title: ProjectTitle,
	pub description: Option<ProjectDescription>,
	pub instruction: Option<ProjectInstruction>,
	pub created_at: DateTime<Utc>,
	pub updated_at: DateTime<Utc>,
}

impl Project {
	/// `title`, `description` and `instruction` arrive validated; the id and
	/// timestamps are minted here. The folder on disk is derived from `id`
	/// and provisioned by the create handler.
	pub fn try_new(
		user_id: UserId,
		title: ProjectTitle,
		description: Option<ProjectDescription>,
		instruction: Option<ProjectInstruction>,
	) -> Result<Self> {
		let now = Utc::now();
		Ok(Self {
			id: ProjectId::new(),
			user_id,
			title,
			description,
			instruction,
			created_at: now,
			updated_at: now,
		})
	}
}

/// One file in a project's shared folder, as the project page lists it.
#[derive(Debug, Clone)]
pub struct ProjectFileEntry {
	pub path: RelativePath,
	pub size: StoredBytes,
}

impl Serialize for ProjectFileEntry {
	fn serialize<S: serde::Serializer>(
		&self,
		serializer: S,
	) -> std::result::Result<S::Ok, S::Error> {
		use serde::ser::SerializeStruct;
		let mut state = serializer.serialize_struct("ProjectFileEntry", 2)?;
		state.serialize_field("path", self.path.as_str())?;
		state.serialize_field("size", &self.size)?;
		state.end()
	}
}

// --- Request payloads ---

/// Raw request shape for creating a project.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateProjectPayload {
	pub title: ProjectTitle,
	#[serde(default)]
	pub description: Option<ProjectDescription>,
	#[serde(default)]
	pub instruction: Option<ProjectInstruction>,
}

/// Raw request shape for updating a project. The double options follow the
/// conversation PATCH rules: absent = leave unchanged, null or "" = clear,
/// a value = set (validated and capped by the field type).
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateProjectPayload {
	pub title: Option<ProjectTitle>,
	#[serde(default, with = "description_opt")]
	pub description: Option<Option<ProjectDescription>>,
	#[serde(default, with = "instruction_opt")]
	pub instruction: Option<Option<ProjectInstruction>>,
}

mod description_opt {
	use super::ProjectDescription;
	use serde::{Deserialize, Deserializer};

	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<Option<Option<ProjectDescription>>, D::Error> {
		match Option::<String>::deserialize(deserializer)? {
			None => Ok(Some(None)),
			Some(s) if s.trim().is_empty() => Ok(Some(None)),
			Some(s) => ProjectDescription::try_new(&s)
				.map(|d| Some(Some(d)))
				.map_err(serde::de::Error::custom),
		}
	}
}

mod instruction_opt {
	use super::ProjectInstruction;
	use serde::{Deserialize, Deserializer};

	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<Option<Option<ProjectInstruction>>, D::Error> {
		match Option::<String>::deserialize(deserializer)? {
			None => Ok(Some(None)),
			Some(s) if s.trim().is_empty() => Ok(Some(None)),
			Some(s) => ProjectInstruction::try_new(&s)
				.map(|i| Some(Some(i)))
				.map_err(serde::de::Error::custom),
		}
	}
}

// --- Row decoding ---

impl TryFrom<&rusqlite::Row<'_>> for Project {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Project {
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			title: ProjectTitle::try_new(&row.get::<_, String>("title")?)?,
			description: row
				.get::<_, Option<String>>("description")?
				.filter(|d| !d.trim().is_empty())
				.map(|d| ProjectDescription::try_new(&d))
				.transpose()?,
			instruction: row
				.get::<_, Option<String>>("instruction")?
				.filter(|i| !i.trim().is_empty())
				.map(|i| ProjectInstruction::try_new(&i))
				.transpose()?,
			created_at: row_datetime(row, "created_at")?,
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

#[cfg(test)]
#[path = "projects.test.rs"]
mod tests;
