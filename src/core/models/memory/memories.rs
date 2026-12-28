use crate::{Error, Result, core::models::filesystem::SafePath, newtype};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The tree's taxonomy: `profile.md` at the root, everything else inside
/// `people/`, `projects/`, `topics/` or `areas/` (nesting allowed below a
/// folder). Enforced on the path itself so weak models cannot invent
/// folders; a rejected tool call self-corrects via the error text.
pub(crate) const FOLDERS: [&str; 4] = ["people", "projects", "topics", "areas"];

/// Bounded depth of the memory tree, taxonomy included (the listing walk
/// shares the same bound).
pub(crate) const MAX_DEPTH: usize = 2;

/// Per-file content cap, keeping one account's memory tree small enough to
/// inject into a chat prompt and return in one list response.
pub const FILE_MAX_BYTES: usize = 64 * 1024;

/// Whole-tree limits: files and aggregate content bytes.
pub const MAX_FILES: usize = 200;
pub const TOTAL_MAX_BYTES: usize = 256 * 1024;

/// One import request may carry at most this many files (the tree cap) and
/// aggregate content bytes (the tree byte cap).
pub const IMPORT_MAX_FILES: usize = MAX_FILES;
/// Longest client-supplied import path accepted.
pub const IMPORT_PATH_MAX_CHARS: usize = 512;

newtype!(
	/// The markdown content of one memory file, within the per-file byte
	/// cap. Construction is the validation.
	MemoryContent(String)
);

impl MemoryContent {
	pub fn try_new(content: &str) -> Result<Self> {
		if content.len() > FILE_MAX_BYTES {
			return Err(Error::Chat(format!("memory file must not exceed {FILE_MAX_BYTES} bytes")));
		}
		Ok(Self(content.to_string()))
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}
}

impl<'de> Deserialize<'de> for MemoryContent {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		MemoryContent::try_new(&s).map_err(serde::de::Error::custom)
	}
}

newtype!(
	/// Relative path of one memory file under the account's memories root
	/// (`people/jane.md`). Construction is the validation: `try_new` normalizes
	/// through `SafePath` (traversal-free), enforces `.md` only, no dotfiles,
	/// bounded depth, and the tree's taxonomy — so a `MemoryPath` in memory is
	/// always safe to join with the root.
	MemoryPath(String),
	derive(Serialize, Eq, PartialOrd, Ord)
);

impl MemoryPath {
	pub fn try_new(raw: &str) -> Result<Self> {
		// traversal and malformed input are client errors, not filesystem errors
		let relative = SafePath::new(raw.trim_start_matches('/'))
			.map_err(|e| Error::Chat(format!("invalid memory path: {e}")))?;
		let path = relative.as_str().trim_end_matches('/').to_string();

		if path.is_empty() {
			return Err(Error::Chat("memory path must not be empty".to_string()));
		}
		if !path.ends_with(".md") {
			return Err(Error::Chat("memory files must be .md".to_string()));
		}
		if path.split('/').any(|part| part.starts_with('.')) {
			return Err(Error::Chat("memory paths must not contain dot files".to_string()));
		}
		if path.split('/').count() > MAX_DEPTH {
			return Err(Error::Chat(format!(
				"memory paths may be at most {MAX_DEPTH} levels deep"
			)));
		}

		let parts: Vec<&str> = path.split('/').collect();
		let allowed = match parts.first() {
			Some(&"profile.md") => parts.len() == 1,
			Some(folder) if FOLDERS.contains(folder) => true,
			_ => false,
		};
		if !allowed {
			return Err(Error::Chat(format!(
				"memory files live in people/, projects/, topics/ or areas/, or are profile.md; got {path}"
			)));
		}

		Ok(Self(path))
	}
}

/// One memory file: a short markdown note (frontmatter, wiki-links) the
/// chat agent writes and the account edits. Another user's files never
/// load.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryFile {
	pub path: MemoryPath,
	pub content: String,
	pub updated_at: DateTime<Utc>,
}

/// Raw request shape for saving memory files: the file's markdown content,
/// validated (`MemoryContent`) at the boundary.
#[derive(Debug, Deserialize)]
pub struct SaveMemoryPayload {
	pub content: MemoryContent,
}

/// Raw request shape for bulk memory import: the client-picked markdown
/// files, mapped into the tree by the importer. Construction validates the
/// batch count, per-file content cap, path length and aggregate bytes before
/// the handler ever writes anything; the fields are private so every
/// constructor goes through [`ImportMemoriesPayload::try_new`].
#[derive(Debug)]
pub struct ImportMemoriesPayload {
	files: Vec<ImportedFile>,
}

impl ImportMemoriesPayload {
	pub fn try_new(files: Vec<ImportedFile>) -> Result<Self> {
		if files.len() > IMPORT_MAX_FILES {
			return Err(Error::Chat(format!(
				"at most {IMPORT_MAX_FILES} memory files may be imported at once"
			)));
		}
		let mut total_bytes = 0usize;
		for file in &files {
			total_bytes = total_bytes
				.checked_add(file.content().as_str().len())
				.ok_or_else(|| Error::Chat("import content is too large".to_string()))?;
		}
		if total_bytes > TOTAL_MAX_BYTES {
			return Err(Error::Chat(format!(
				"import content must not exceed {TOTAL_MAX_BYTES} bytes"
			)));
		}
		Ok(Self {
			files,
		})
	}

	pub fn files(&self) -> &[ImportedFile] {
		&self.files
	}

	pub fn into_files(self) -> Vec<ImportedFile> {
		self.files
	}
}

impl<'de> Deserialize<'de> for ImportMemoriesPayload {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		#[derive(Deserialize)]
		struct Raw {
			files: Vec<ImportedFile>,
		}

		let raw = Raw::deserialize(deserializer)?;
		Self::try_new(raw.files).map_err(serde::de::Error::custom)
	}
}

/// One memory file offered to a bulk import: the client-side path (often from
/// another assistant's export) plus validated markdown content. The importer
/// maps the path into the tree's taxonomy before writing. Construction is the
/// validation for both fields.
#[derive(Debug, Clone)]
pub struct ImportedFile {
	path: String,
	content: MemoryContent,
}

impl ImportedFile {
	pub fn try_new(path: String, content: MemoryContent) -> Result<Self> {
		if path.chars().count() > IMPORT_PATH_MAX_CHARS {
			return Err(Error::Chat(format!(
				"import path must not exceed {IMPORT_PATH_MAX_CHARS} characters"
			)));
		}
		Ok(Self {
			path,
			content,
		})
	}

	pub fn path(&self) -> &str {
		&self.path
	}

	pub fn content(&self) -> &MemoryContent {
		&self.content
	}
}

impl<'de> Deserialize<'de> for ImportedFile {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		#[derive(Deserialize)]
		struct Raw {
			path: String,
			content: MemoryContent,
		}

		let raw = Raw::deserialize(deserializer)?;
		ImportedFile::try_new(raw.path, raw.content).map_err(serde::de::Error::custom)
	}
}

/// One file the bulk import left out, and why.
#[derive(Debug, Clone, Serialize)]
pub struct ImportSkipped {
	pub path: String,
	pub reason: String,
}

/// Outcome of a bulk import: what landed, and what was skipped with reasons.
#[derive(Debug, Clone, Serialize)]
pub struct ImportReport {
	pub imported: Vec<MemoryFile>,
	pub skipped: Vec<ImportSkipped>,
}

/// One memory file sitting in the trash, as the settings' "recently deleted"
/// section lists it. The timestamp is when the delete moved it there; the
/// background purge removes it a day later.
#[derive(Debug, Clone, Serialize)]
pub struct TrashedMemory {
	pub path: MemoryPath,
	pub deleted_at: DateTime<Utc>,
}
