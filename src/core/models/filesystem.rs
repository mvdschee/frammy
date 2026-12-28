//! Filesystem: the path validation and safe path types.

use crate::{Error, Result, newtype};
use serde::{Deserialize, Serialize};
use std::{
	env,
	path::{Component, Path, PathBuf},
};

// --- SAFEPATH ---
newtype!(
	/// Safe path is a constructed string that has been through
	/// validation that it cannot traverse above its root. Joining it through
	/// `filesystem::safe_path` also checks that it stays inside that base.
	///
	/// It doens't validated that the file exist only that the path is safe to use
	SafePath(String)
);

impl SafePath {
	/// Normalizes the string into path components without touching the
	/// filesystem: `.`/`..` resolved lexically, traversal above the root
	/// rejected, at most one leading slash kept. The result is safe to use
	/// against any base directory.
	pub fn new(path: &str) -> Result<Self> {
		let normalized: PathBuf = normalize_components(path)?;
		normalized
			.to_str()
			.map(|s| SafePath(s.to_string()))
			.ok_or_else(|| Error::FileSystem("Invalid UTF-8 path".to_string()))
	}

	/// The base directory itself (empty normalized path).
	pub fn root() -> Self {
		SafePath(String::new())
	}
}

/// Normalizes a path into its components, resolving `..` and `.` without
/// accessing the filesystem (unlike `fs::canonicalize`, which requires the
/// path to exist). Traversal above the root is rejected; at most one leading
/// slash is kept, so an absolute input stays absolute.
fn normalize_components(file_path: &str) -> Result<PathBuf> {
	// foxguard: ignore[rs/no-path-traversal]
	// this is the traversal defense itself: components are normalized here
	// (`..` resolved, traversal above the root rejected) before any path is
	// used against the filesystem
	let file_path = Path::new(file_path);

	let mut components = Vec::new();
	let mut absolute = false;

	for component in file_path.components() {
		match component {
			Component::Prefix(_) => {
				return Err(Error::FileSystem("Prefix component not allowed".to_string()));
			},
			Component::RootDir => {
				// keep at most one leading slash: "/etc/passwd" and
				// "//etc/passwd" both normalize to "/etc/passwd"
				absolute = true;
			},
			Component::CurDir => {}, // .
			Component::ParentDir => {
				// ..
				if components.pop().is_none() && !absolute {
					return Err(Error::FileSystem(
						"Path traverses above the base directory".to_string(),
					));
				}
			},
			Component::Normal(c) => components.push(c),
		}
	}

	let mut result = PathBuf::new();
	if absolute {
		result.push(Path::new("/"));
	}
	for component in components {
		result.push(component);
	}
	Ok(result)
}

// --- CONFIG PATH ---
// Trusted, operator-supplied path from environment configuration. Unlike
// `RelativePath`, a leading slash is absolute, and relative values resolve
// against the process working directory; the result is always absolute.
newtype!(
	/// Trusted absolute path from operator configuration (`DATA_DIR`,
	/// `ASSETS_DIR`, the store files). Constructed only through
	/// [`ConfigPath::try_new`], which resolves relative values against the
	/// working directory and normalizes the result.
	ConfigPath(SafePath)
);

impl ConfigPath {
	/// Resolves a configured path: absolute values stay absolute as
	/// configured, relative values are joined onto the process working
	/// directory. The result is normalized lexically and always absolute.
	pub fn try_new(raw: &str) -> Result<Self> {
		let trimmed = raw.trim();
		if trimmed.is_empty() {
			return Err(Error::Config("path must not be empty".to_string()));
		}
		let resolved = if trimmed.starts_with('/') {
			trimmed.to_string()
		} else {
			let cwd = env::current_dir()
				.map_err(|e| Error::Config(format!("cannot resolve relative path: {e}")))?;
			let cwd = cwd.to_str().ok_or_else(|| {
				Error::Config("working directory must be valid UTF-8".to_string())
			})?;
			format!("{cwd}/{trimmed}")
		};
		let normalized =
			SafePath::new(&resolved).map_err(|e| Error::Config(format!("invalid path: {e}")))?;
		if !normalized.as_str().starts_with('/') {
			return Err(Error::Config("path must resolve to an absolute path".to_string()));
		}
		Ok(Self(normalized))
	}

	/// Joins a validated relative child onto this base (derived store files).
	pub fn join_relative(&self, relative: &RelativePath) -> Result<Self> {
		if relative.as_str().starts_with('/') {
			return Err(Error::Config("relative path must not be absolute".to_string()));
		}
		let joined = format!("{}/{}", self.as_str(), relative.as_str());
		let normalized =
			SafePath::new(&joined).map_err(|e| Error::Config(format!("invalid path: {e}")))?;
		Ok(Self(normalized))
	}
}

impl AsRef<SafePath> for ConfigPath {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

// --- CONVERSATION PATH ---
newtype!(
	/// Absolute path of one conversation's tool workspace. Constructed through
	/// `safe_path` (validated), so it is safe to hand to tools without further
	/// checks.
	ConversationPath(SafePath)
);

impl ConversationPath {
	/// Wraps a validated absolute path.
	pub fn try_new(path: SafePath) -> Result<Self> {
		require_absolute(&path)?;
		Ok(ConversationPath(path))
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

// --- ARTIFACT PATH ---
newtype!(
	/// Absolute path of one artifact's folder (`{data_dir}/{user_id}/artifacts/{id}`).
	/// Constructed through `safe_path` (validated), so it is safe to hand to
	/// filesystem helpers without further checks.
	ArtifactPath(SafePath)
);

impl ArtifactPath {
	/// Wraps a validated absolute path.
	pub fn try_new(path: SafePath) -> Result<Self> {
		require_absolute(&path)?;
		Ok(ArtifactPath(path))
	}
}

/// Unwraps back to the `SafePath` for filesystem handlers.
impl AsRef<SafePath> for ArtifactPath {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl From<ArtifactPath> for SafePath {
	fn from(path: ArtifactPath) -> Self {
		path.0
	}
}

// --- PROJECT PATH ---
newtype!(
	/// Absolute path of one project's shared folder
	/// (`{data_dir}/{user_id}/projects/{id}`). Constructed through `safe_path`
	/// (validated), so it is safe to hand to filesystem helpers without further
	/// checks.
	ProjectPath(SafePath)
);

impl ProjectPath {
	/// Wraps a validated absolute path.
	pub fn try_new(path: SafePath) -> Result<Self> {
		require_absolute(&path)?;
		Ok(ProjectPath(path))
	}
}

/// Unwraps back to the `SafePath` for filesystem handlers.
impl AsRef<SafePath> for ProjectPath {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl From<ProjectPath> for SafePath {
	fn from(path: ProjectPath) -> Self {
		path.0
	}
}

// --- TOOL WORKSPACE ---
newtype!(
	/// Absolute path of the directory a chat's file tools work in: the
	/// conversation's workspace, the linked artifact's folder, or the
	/// project's shared folder. Constructed only from those trusted path
	/// types, so it is safe to hand to tools without further checks.
	ToolWorkspace(SafePath)
);

impl From<ConversationPath> for ToolWorkspace {
	fn from(path: ConversationPath) -> Self {
		ToolWorkspace(path.0)
	}
}

impl From<ArtifactPath> for ToolWorkspace {
	fn from(path: ArtifactPath) -> Self {
		ToolWorkspace(path.0)
	}
}

impl From<ProjectPath> for ToolWorkspace {
	fn from(path: ProjectPath) -> Self {
		ToolWorkspace(path.0)
	}
}

/// Unwraps back to the `SafePath` for filesystem handlers.
impl AsRef<SafePath> for ToolWorkspace {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl From<ToolWorkspace> for SafePath {
	fn from(path: ToolWorkspace) -> Self {
		path.0
	}
}

// --- RELATIVE PATH ---
// Workspace-relative path from the model (or a URL), validated and
// normalized through `SafePath::new`; safe to join with any base directory
// without further checks. An empty path is the base itself.
newtype!(
	/// Validated workspace-relative path. Constructed through
	/// `RelativePath::try_new` (normalized, no traversal), so it is safe to
	/// resolve against any base.
	RelativePath(SafePath)
);

/// Unwraps back to the `SafePath` for filesystem handlers.
impl AsRef<SafePath> for RelativePath {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl RelativePath {
	/// Validates and normalizes a relative path (model-supplied or from a
	/// URL): leading slashes are stripped (a leading slash means "relative to
	/// the base"), `.` and `..` resolved without touching the filesystem,
	/// traversal above the root rejected.
	pub fn try_new(raw: &str) -> Result<Self> {
		let path = SafePath::new(raw.trim_start_matches('/'))?;
		if path.as_str().starts_with('/') {
			return Err(Error::FileSystem("path must be relative".to_string()));
		}
		Ok(RelativePath(path))
	}

	/// The base directory itself (empty normalized path).
	pub fn root() -> Self {
		RelativePath(SafePath::root())
	}

	/// The parent relative path, one level up. `None` for the empty root
	/// path; a top-level file's parent is [`RelativePath::root`].
	pub fn parent(&self) -> Option<RelativePath> {
		let raw = self.as_str();
		if raw.is_empty() {
			return None;
		}
		match raw.rsplit_once('/') {
			Some((parent, _)) => RelativePath::try_new(parent).ok(),
			None => Some(RelativePath::root()),
		}
	}

	/// The final path component, if any.
	pub fn file_name(&self) -> Option<&str> {
		let raw = self.as_str();
		if raw.is_empty() {
			return None;
		}
		raw.rsplit('/').next()
	}

	/// Joins a validated child path onto this one.
	pub fn join(&self, child: &RelativePath) -> Result<RelativePath> {
		if child.as_str().is_empty() {
			return Ok(self.clone());
		}
		if self.as_str().is_empty() {
			return Ok(child.clone());
		}
		RelativePath::try_new(&format!("{}/{}", self.as_str(), child.as_str()))
	}
}

/// Rejects relative paths for the absolute-folder wrapper types.
fn require_absolute(path: &SafePath) -> Result<()> {
	if !path.as_str().starts_with('/') {
		return Err(Error::FileSystem("path must be absolute".to_string()));
	}
	Ok(())
}

// --- UPLOAD FILE NAME ---
newtype!(
	/// A file name uploaded by a user: a single path segment, trimmed, bounded,
	/// no control characters. Construction is the validation, so every upload
	/// route shares the same rules. Folder-specific restrictions (like hidden
	/// names in a project folder) wrap this type.
	UploadFileName(String),
	derive(Serialize, Eq)
);

impl UploadFileName {
	pub fn try_new(raw: &str) -> Result<Self> {
		let name = raw.trim();
		if name.is_empty() {
			return Err(Error::Upload("file name must not be empty".to_string()));
		}
		if name == "." || name == ".." {
			return Err(Error::Upload("file name must not be a dot entry".to_string()));
		}
		if name.contains('/') || name.contains('\\') {
			return Err(Error::Upload("file name must not contain path separators".to_string()));
		}
		if name.chars().any(char::is_control) {
			return Err(Error::Upload("file name must not contain control characters".to_string()));
		}
		if name.chars().count() > 255 {
			return Err(Error::Upload("file name must not exceed 255 characters".to_string()));
		}
		Ok(Self(name.to_string()))
	}
}

impl<'de> Deserialize<'de> for UploadFileName {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		UploadFileName::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- REPLACE ALL ---
// Semantic bool for `edit_file`: replace every match of the search text
// instead of requiring exactly one. Distinct from every other bool.
newtype!(
	/// Whether `edit_file` replaces all matches of `old_string` rather than
	/// requiring a unique match.
	ReplaceAll(bool),
	derive(Copy)
);

impl ReplaceAll {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn value(self) -> bool {
		self.0
	}
}

// --- STORAGE ENTRIES ---
newtype!(
	/// A count of filesystem entries (files plus directories) under one
	/// account's storage root. Distinct from byte counts and every other
	/// number: a swap does not compile.
	StorageEntries(u64),
	derive(Copy, Eq, PartialOrd, Ord)
);

impl StorageEntries {
	pub const fn new(value: u64) -> Self {
		Self(value)
	}

	pub const fn value(self) -> u64 {
		self.0
	}
}

#[cfg(test)]
#[path = "filesystem.test.rs"]
mod tests;
