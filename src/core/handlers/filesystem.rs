//! Filesystem: the file operations and path validation.

use crate::{
	Error, Result,
	config::{DIR_PERMISSION, FILE_PERMISSION},
	core::models::filesystem::{RelativePath, SafePath},
	services::image_processing,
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

/// Writes a file under `base` at a validated relative path: the path is
/// normalized and confined to `base` via `safe_path`, missing parent
/// directories are created, and the content is written with the standard
/// file permission. Returns the confined absolute path.
pub fn write_file_under(base: &str, relative_path: &str, content: &[u8]) -> Result<SafePath> {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with safe_path (normalize + confine to base) before any
	// filesystem access; the parent is only ever `base` itself or a
	// subdirectory of it
	let full = safe_path(base, relative_path)?;
	let parent =
		parent_dir(&full).ok_or_else(|| Error::FileSystem(format!("{full} has no parent")))?;

	if !check_path_exists(&parent) {
		create_dir(&parent)?;
	}
	write_file(&full, content)?;
	Ok(full)
}

/// Reads bytes for serving to a client: rejects symlinks (an escape hatch out
/// of a confined directory) and everything that is not a regular file (a FIFO
/// would block the read, a device node could flood it), and checks `max_bytes`
/// from the metadata before reading.
pub fn read_regular_file(file_path: &SafePath, max_bytes: u64) -> Result<Vec<u8>> {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath; symlink and file-type checked below
	let metadata = fs::symlink_metadata(file_path.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to stat {}: {e}", file_path)))?;

	let file_type = metadata.file_type();
	if file_type.is_symlink() {
		return Err(Error::FileSystem(format!("{} is a symlink", file_path)));
	}
	if !file_type.is_file() {
		return Err(Error::FileSystem(format!("{} is not a regular file", file_path)));
	}
	if metadata.len() > max_bytes {
		return Err(Error::FileSystem(format!(
			"{} is {} bytes, over the {max_bytes}-byte limit",
			file_path,
			metadata.len()
		)));
	}

	read_file(file_path)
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

/// Header-safe filename: drops control characters and the characters that
/// could terminate the quoted `Content-Disposition` value.
pub fn sanitize_filename(name: &str) -> String {
	let sanitized: String =
		name.chars().filter(|c| !c.is_control() && *c != '"' && *c != '\\').collect();
	if sanitized.is_empty() {
		"file".to_string()
	} else {
		sanitized
	}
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

/// Validates and normalizes a relative path (model-supplied or from a URL):
/// components only, `..` and `.` resolved without touching the filesystem,
/// traversal above the root rejected, leading slashes stripped. The result is
/// safe to join with any base directory.
pub fn validate_relative(file_path: &str) -> Result<RelativePath> {
	// foxguard: ignore[rs/no-path-traversal]
	// user input is validated (components normalized) before returning
	let normalized = normalize_components(file_path)?;
	normalized
		.to_str()
		.map(|s| RelativePath::from(SafePath::from(s.to_string())))
		.ok_or_else(|| Error::FileSystem("Invalid UTF-8 path".to_string()))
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
	let relative_path = normalize_components(file_path)?;
	let full_path = base_path.join(relative_path);

	// Ensure the result is valid UTF-8
	full_path
		.to_str()
		.map(|s| SafePath::from(s.to_string()))
		.ok_or_else(|| Error::FileSystem("Invalid UTF-8 path".to_string()))
}

/// Media type of stored bytes for serving: byte-sniffing first, then a
/// filename-extension fallback for types the sniffer does not cover, then a
/// generic default.
pub fn sniff_media_type(bytes: &[u8], relative: &str) -> String {
	if let Some(media) = image_processing::sniff(bytes) {
		return media.as_str().to_string();
	}
	let extension = relative.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
	match extension.as_str() {
		"txt" | "md" | "csv" | "json" | "rs" | "ts" | "js" | "py" | "html" | "css" | "toml"
		| "yaml" | "yml" => "text/plain",
		"pdf" => "application/pdf",
		"zip" => "application/zip",
		"svg" => "image/svg+xml",
		"mp3" => "audio/mpeg",
		"mp4" => "video/mp4",
		_ => "application/octet-stream",
	}
	.to_string()
}

/// Normalizes a path into its components, resolving `..` and `.` without
/// accessing the filesystem (unlike `fs::canonicalize`, which requires the
/// path to exist). Traversal above the root is rejected.
fn normalize_components(file_path: &str) -> Result<PathBuf> {
	// foxguard: ignore[rs/no-path-traversal]
	// this is the traversal defense itself: components are normalized here
	// (`..` resolved, traversal above the root rejected) before any path is
	// used against the filesystem
	let file_path = Path::new(file_path);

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

	Ok(components.iter().collect())
}
