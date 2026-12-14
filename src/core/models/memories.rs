//! Memories: the memory file types and validation.

use crate::newtype;
use serde::{Deserialize, Serialize};

newtype!(
	/// Relative path of one memory file under the account's memories root
	/// (`people/jane.md`). Validated through `validate_memory_path`: `.md` only,
	/// no dotfiles, bounded depth, no traversal — safe to join with the root.
	MemoryPath(String),
	derive(Serialize, Eq, PartialOrd, Ord)
);

impl From<String> for MemoryPath {
	fn from(s: String) -> Self {
		MemoryPath(s)
	}
}

/// One memory file: a short markdown note (frontmatter, wiki-links) the
/// chat agent writes and the account edits. Another user's files never
/// load.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryFile {
	pub path: MemoryPath,
	pub content: String,
	pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// Raw request shape for saving memory files: the file's markdown content.
#[derive(Debug, Deserialize)]
pub struct SaveMemoryPayload {
	pub content: String,
}

/// Raw request shape for bulk memory import: the client-picked markdown
/// files, mapped into the tree by the importer.
#[derive(Debug, Deserialize)]
pub struct ImportMemoriesPayload {
	pub files: Vec<ImportedFile>,
}

/// One memory file offered to a bulk import: the client-side path (often from
/// another assistant's export) plus markdown content. The importer maps the
/// path into the tree's taxonomy before writing.
#[derive(Debug, Clone, Deserialize)]
pub struct ImportedFile {
	pub path: String,
	pub content: String,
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
