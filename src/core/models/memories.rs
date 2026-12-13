use crate::newtype;
use serde::Serialize;

newtype!(
/// Relative path of one memory file under the account's memories root
/// (`people/jane.md`). Validated through `validate_memory_path`: `.md` only,
/// no dotfiles, bounded depth, no traversal — safe to join with the root.
   MemoryPath(String), derive(Serialize, Eq, PartialOrd, Ord));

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
