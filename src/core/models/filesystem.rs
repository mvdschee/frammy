//! Filesystem: the path validation and safe path types.

use crate::newtype;

// --- SAFEPATH ---
newtype!(
	/// Safe path is a constructed string that has been through
	/// validation that it can escape its base
	/// no further checks are needed it is safe to use
	///
	/// It doens't validated that the file exist only that the path is safe to use
	SafePath(String)
);

impl From<String> for SafePath {
	fn from(s: String) -> Self {
		SafePath(s)
	}
}

// --- CONVERSATION PATH ---
newtype!(
	/// Absolute path of one conversation's tool workspace. Constructed through
	/// `safe_path` (validated), so it is safe to hand to tools without further
	/// checks.
	ConversationPath(SafePath)
);

impl From<SafePath> for ConversationPath {
	fn from(path: SafePath) -> Self {
		ConversationPath(path)
	}
}

/// Unwraps back to the `SafePath` for filesystem handlers.
impl AsRef<SafePath> for ConversationPath {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl From<ConversationPath> for SafePath {
	fn from(path: ConversationPath) -> Self {
		path.0
	}
}

// --- RELATIVE PATH ---
// Workspace-relative path from the model (or a URL), validated and
// normalized through `filesystem::validate_relative`; safe to join with any
// base directory without further checks. An empty path is the base itself.
newtype!(
	/// Validated workspace-relative path. Constructed through
	/// `filesystem::validate_relative` (normalized, no traversal), so it is
	/// safe to resolve against any base.
	RelativePath(SafePath)
);

impl From<SafePath> for RelativePath {
	fn from(path: SafePath) -> Self {
		RelativePath(path)
	}
}

/// Unwraps back to the `SafePath` for filesystem handlers.
impl AsRef<SafePath> for RelativePath {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl RelativePath {
	/// The base directory itself (empty normalized path).
	pub fn root() -> Self {
		RelativePath(SafePath::from(String::new()))
	}
}
