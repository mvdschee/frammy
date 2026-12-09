use crate::{
	Error, Result,
	config::{DIR_PERMISSION, FILE_PERMISSION},
	core::models::filesystem::SafePath,
};
use std::{
	fs::{self, DirBuilder},
	io::Write,
	os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
	path::{Component, Path, PathBuf},
};

pub fn create_dir(dir_path: &SafePath) -> Result<()> {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath
	DirBuilder::new().recursive(true).mode(DIR_PERMISSION).create(dir_path.as_str())?;

	Ok(())
}

pub fn write_file(file_path: &SafePath, content: &[u8]) -> Result<()> {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath
	let path = Path::new(file_path.as_str());
	if let Some(parent) = path.parent()
		&& !parent.exists()
	{
		return Err(Error::FileSystem(format!("Parent directory {:?} does not exist", parent)));
	}

	// for safty we use 0600 (owner only read/write) as read/write permission
	let mut file = fs::OpenOptions::new()
		.write(true)
		.create(true)
		.truncate(true)
		.mode(FILE_PERMISSION)
		.open(file_path.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to open {}: {}", file_path, e)))?;

	file.set_permissions(fs::Permissions::from_mode(FILE_PERMISSION)).map_err(|e| {
		Error::FileSystem(format!("Failed to set permissions {}: {}", file_path, e))
	})?;

	file.write_all(content)
		.map_err(|e| Error::FileSystem(format!("Failed to write {}: {}", file_path, e)))?;

	Ok(())
}

pub fn read_file(file_path: &SafePath) -> Result<Vec<u8>> {
	let file = fs::read(file_path.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to read {}: {}", file_path, e)))?;

	Ok(file)
}

pub fn check_path_exists(path: &SafePath) -> bool {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath
	Path::new(path.as_str()).exists()
}

/// Moves a file to a new name in the same filesystem. Permissions and
/// content are preserved.
pub fn rename(from: &SafePath, to: &SafePath) -> Result<()> {
	// foxguard: ignore[rs/no-path-traversal]
	// both validated with SafePath
	fs::rename(from.as_str(), to.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to rename {}: {}", from.as_str(), e)))
}

/// The size of an existing file, in bytes.
pub fn file_size(path: &SafePath) -> Result<u64> {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath
	fs::metadata(path.as_str())
		.map(|m| m.len())
		.map_err(|e| Error::FileSystem(format!("Failed to stat {}: {e}", path)))
}

/// The parent directory of `path`, exactly one level up. `None` for a root
/// path. The caller is responsible for the result still being confined to
/// its base directory (inputs normally come from `safe_path`).
pub fn parent_dir(path: &SafePath) -> Option<SafePath> {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath; takes one component off, never traverses
	std::path::Path::new(path.as_str())
		.parent()
		.map(|p| SafePath::from(p.to_string_lossy().to_string()))
}

/// Constructs a safe path by joining `base` and `file_path` and normalizing it.
/// It prevents directory traversal attacks by ensuring `file_path` does not escape `base` logically.
/// Does not require the file to exist.
pub fn safe_path(base: &str, file_path: &str) -> Result<SafePath> {
	// foxguard: ignore[rs/no-path-traversal]
	// no user input is used here, so we can safely use Path::new directly
	let base_path = Path::new(base);
	// foxguard: ignore[rs/no-path-traversal]
	// user inputs is validated before returning full_path
	let file_path = Path::new(file_path);

	// Normalize the user path to resolve '..' and '.' without accessing the filesystem
	// This is critical because fs::canonicalize requires the path to exist.
	let mut components = Vec::new();

	for component in file_path.components() {
		match component {
			Component::Prefix(_) => {
				return Err(Error::FileSystem("Prefix component not allowed".to_string()));
			},
			Component::RootDir => {
				// a leading slash is stripped: "/etc/passwd" is "etc/passwd",
				// relative to the base
			},
			Component::CurDir => {}, // .
			Component::ParentDir => {
				// ..
				if components.pop().is_none() {
					return Err(Error::FileSystem(
						"Path traverses above the base directory".to_string(),
					));
				}
			},
			Component::Normal(c) => components.push(c),
		}
	}

	let relative_path: PathBuf = components.iter().collect();
	let full_path = base_path.join(relative_path);

	// Ensure the result is valid UTF-8
	full_path
		.to_str()
		.map(|s| SafePath::from(s.to_string()))
		.ok_or_else(|| Error::FileSystem("Invalid UTF-8 path".to_string()))
}
