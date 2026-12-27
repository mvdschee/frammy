//! Filesystem: the file operations and path validation.

pub mod confined;

use crate::{
	Error, Result,
	config::{DIR_PERMISSION, FILE_PERMISSION},
	core::models::{
		auth::UserId,
		chat::conversations::{MediaType, ServeMediaType, StoredBytes},
		config::DataDir,
		filesystem::{RelativePath, SafePath},
	},
	services::image_processing,
};
use chrono::{DateTime, Utc};
use std::{
	fs::{self, DirBuilder},
	io::{Read, Write},
	os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
	path::Path,
};

/// Largest single file an upload, share, or serving route accepts.
pub const MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;
/// Multipart upload route body limit (one file plus multipart overhead).
pub const UPLOAD_BODY_LIMIT: usize = MAX_UPLOAD_BYTES + 5 * 1024 * 1024;
/// Most bytes one account's data directory may hold across uploads,
/// workspaces, project folders, artifacts and memories.
pub const USER_STORAGE_MAX_BYTES: u64 = 5 * 1024 * 1024 * 1024;

/// Rejects content over [`MAX_UPLOAD_BYTES`]; the message is client-safe.
pub fn check_upload_size(content: &[u8]) -> Result<()> {
	if content.len() > MAX_UPLOAD_BYTES {
		return Err(Error::Upload(format!("file exceeds the {MAX_UPLOAD_BYTES}-byte limit")));
	}
	Ok(())
}

/// One account's root directory under the data dir: every user-owned file
/// (workspaces, projects, artifacts, memories) lives below it.
pub fn user_root(data_dir: &DataDir, user_id: UserId) -> Result<SafePath> {
	safe_path(data_dir.as_str(), &user_id.to_string())
}

/// Total bytes of regular files under `base`, stopping once the sum passes
/// `limit`. Symlinks are skipped (the same escape-hatch rule as
/// [`list_regular_files`]); a missing base directory is 0 bytes.
pub fn dir_size_bytes(base: &SafePath, limit: u64) -> Result<u64> {
	if !check_path_exists(base) {
		return Ok(0);
	}
	let mut total = 0u64;
	let mut stack = vec![base.clone()];
	while let Some(dir) = stack.pop() {
		if total > limit {
			break;
		}
		// foxguard: ignore[rs/no-path-traversal]
		// validated with SafePath: `dir` is `base` or a child joined below
		let read = fs::read_dir(dir.as_str())
			.map_err(|e| Error::FileSystem(format!("Failed to list {}: {e}", dir.as_str())))?;
		for entry in read {
			let entry =
				entry.map_err(|e| Error::FileSystem(format!("Failed to list directory: {e}")))?;
			let file_type = entry
				.file_type()
				.map_err(|e| Error::FileSystem(format!("Failed to inspect entry: {e}")))?;
			if file_type.is_symlink() {
				continue;
			}
			let name = entry.file_name().to_string_lossy().into_owned();
			if name.contains('/') {
				continue;
			}
			if file_type.is_dir() {
				stack.push(safe_path(dir.as_str(), &name)?);
			} else if file_type.is_file() {
				// DirEntry::metadata does not follow symlinks
				let metadata = entry
					.metadata()
					.map_err(|e| Error::FileSystem(format!("Failed to inspect entry: {e}")))?;
				total = total.saturating_add(metadata.len());
				if total > limit {
					return Ok(total);
				}
			}
		}
	}
	Ok(total)
}

/// Rejects a write of `incoming` bytes that would push the account past
/// [`USER_STORAGE_MAX_BYTES`]; the message is client-safe.
pub fn check_storage_quota(root: &SafePath, incoming: StoredBytes) -> Result<()> {
	let used = dir_size_bytes(root, USER_STORAGE_MAX_BYTES)?;
	if used.saturating_add(incoming.value()) > USER_STORAGE_MAX_BYTES {
		return Err(Error::Upload(format!(
			"account storage limit of {USER_STORAGE_MAX_BYTES} bytes reached"
		)));
	}
	Ok(())
}

/// [`check_storage_quota`] for the account's root directory.
pub fn check_user_storage(
	data_dir: &DataDir,
	user_id: UserId,
	incoming: StoredBytes,
) -> Result<()> {
	check_storage_quota(&user_root(data_dir, user_id)?, incoming)
}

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

	// a symlink or directory at the target would redirect or fail the write;
	// refuse it before opening (symlink_metadata never follows the link)
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath; symlink and file type checked here
	if let Ok(metadata) = fs::symlink_metadata(file_path.as_str()) {
		if metadata.file_type().is_symlink() {
			return Err(Error::FileSystem(format!("{file_path} is a symlink")));
		}
		if !metadata.file_type().is_file() {
			return Err(Error::FileSystem(format!("{file_path} is not a regular file")));
		}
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

/// Reads at most `max_bytes` bytes from the start of a regular file: the
/// [`regular_file_metadata`] guards, then a bounded read. Used for inlining
/// text attachments without loading a whole large file.
pub fn read_file_prefix(file_path: &SafePath, max_bytes: usize) -> Result<Vec<u8>> {
	let metadata = regular_file_metadata(file_path)?;
	let to_read = metadata.len().min(max_bytes as u64);
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath
	let file = fs::File::open(file_path.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to open {}: {e}", file_path)))?;
	let mut bytes = Vec::with_capacity(to_read as usize);
	file.take(to_read)
		.read_to_end(&mut bytes)
		.map_err(|e| Error::FileSystem(format!("Failed to read {}: {e}", file_path)))?;
	Ok(bytes)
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

/// Metadata for a regular file that is safe to hand out: rejects symlinks (an
/// escape hatch out of a confined directory) and everything that is not a
/// regular file (a FIFO would block the read, a device node could flood it).
/// A lexical `SafePath` cannot see a symlink, so callers that pass the path to
/// another process (the screenshot browser) run this check too.
pub fn regular_file_metadata(file_path: &SafePath) -> Result<fs::Metadata> {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath; symlink and file-type checked here
	let metadata = fs::symlink_metadata(file_path.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to stat {}: {e}", file_path)))?;

	let file_type = metadata.file_type();
	if file_type.is_symlink() {
		return Err(Error::FileSystem(format!("{} is a symlink", file_path)));
	}
	if !file_type.is_file() {
		return Err(Error::FileSystem(format!("{} is not a regular file", file_path)));
	}
	Ok(metadata)
}

/// Reads bytes for serving to a client: [`regular_file_metadata`] guards, then
/// checks `max_bytes` from the metadata before reading.
pub fn read_regular_file(file_path: &SafePath, max_bytes: u64) -> Result<Vec<u8>> {
	let metadata = regular_file_metadata(file_path)?;
	if metadata.len() > max_bytes {
		return Err(Error::FileSystem(format!(
			"{} is {} bytes, over the {max_bytes}-byte limit",
			file_path,
			metadata.len()
		)));
	}

	read_file(file_path)
}

/// UTF-8 content of a regular file: the [`read_regular_file`] guards
/// (symlink and non-regular-file rejection, size checked before reading),
/// then a UTF-8 decode. A non-UTF-8 file is a filesystem error, not a
/// replacement-character read-back.
pub fn read_utf8_file(file_path: &SafePath, max_bytes: u64) -> Result<String> {
	let bytes = read_regular_file(file_path, max_bytes)?;
	String::from_utf8(bytes).map_err(|_| Error::FileSystem(format!("{file_path} is not UTF-8")))
}

/// Serves a regular file confined under `base`: validates `raw_path` as a
/// relative path, joins it under `base` via `safe_path`, reads the file
/// (symlinks and non-regular files rejected, size checked before reading), and
/// sniffs its media type. The filename is the last path segment made
/// header-safe.
pub struct ServedFile {
	pub bytes: Vec<u8>,
	pub media_type: ServeMediaType,
	pub filename: String,
}

pub fn serve_file_under(base: &SafePath, raw_path: &str, max_bytes: u64) -> Result<ServedFile> {
	let relative = validate_relative(raw_path)?;
	let path = safe_path(base.as_str(), relative.as_str())?;
	let bytes = read_regular_file(&path, max_bytes)?;
	let name = relative.as_str();

	Ok(ServedFile {
		media_type: sniff_media_type(&bytes, name),
		filename: sanitize_filename(name.rsplit('/').next().unwrap_or(name)),
		bytes,
	})
}

/// Recursively lists regular files under `base`, each as a validated path
/// relative to `base` plus its byte size. Dot entries and symlinks are
/// skipped; the walk stops once `max_entries` files are collected. A missing
/// base directory lists as empty.
pub fn list_regular_files(base: &SafePath, max_entries: usize) -> Result<Vec<(RelativePath, u64)>> {
	if !check_path_exists(base) {
		return Ok(Vec::new());
	}
	let mut files = Vec::new();
	// (absolute directory, its path relative to base)
	let mut stack = vec![(base.clone(), String::new())];
	while let Some((dir, prefix)) = stack.pop() {
		if files.len() >= max_entries {
			break;
		}
		// foxguard: ignore[rs/no-path-traversal]
		// validated with SafePath: `dir` is `base` or a child joined below
		let read = fs::read_dir(dir.as_str())
			.map_err(|e| Error::FileSystem(format!("Failed to list {}: {e}", dir.as_str())))?;
		for entry in read {
			if files.len() >= max_entries {
				break;
			}
			let entry =
				entry.map_err(|e| Error::FileSystem(format!("Failed to list directory: {e}")))?;
			let file_type = entry
				.file_type()
				.map_err(|e| Error::FileSystem(format!("Failed to inspect entry: {e}")))?;
			// symlinks are an escape hatch out of a confined directory
			if file_type.is_symlink() {
				continue;
			}
			let name = entry.file_name().to_string_lossy().into_owned();
			if name.starts_with('.') || name.contains('/') {
				continue;
			}
			let relative = if prefix.is_empty() {
				name.clone()
			} else {
				format!("{prefix}/{name}")
			};
			if file_type.is_dir() {
				let child = safe_path(dir.as_str(), &name)?;
				stack.push((child, relative));
			} else if file_type.is_file() {
				let path = safe_path(base.as_str(), &relative)?;
				let size = file_size(&path)?;
				files.push((validate_relative(&relative)?, size));
			}
		}
	}
	files.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
	Ok(files)
}

pub fn check_path_exists(path: &SafePath) -> bool {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath
	Path::new(path.as_str()).exists()
}

/// Returns the last modification time of a file, or the current time if the
/// metadata cannot be read.
pub fn file_modified(path: &SafePath) -> Result<DateTime<Utc>> {
	Ok(fs::symlink_metadata(path.as_str())?
		.modified()
		.map(|t| t.into())
		.unwrap_or_else(|_| Utc::now()))
}

/// Moves a file to a new name in the same filesystem. Permissions and
/// content are preserved.
pub fn rename(from: &SafePath, to: &SafePath) -> Result<()> {
	// foxguard: ignore[rs/no-path-traversal]
	// both validated with SafePath
	fs::rename(from.as_str(), to.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to rename {}: {}", from.as_str(), e)))
}

/// Removes a validated directory tree if it exists. A missing tree is already
/// the goal (idempotent purge).
pub fn remove_dir_tree(path: &SafePath) -> Result<()> {
	// foxguard: ignore[rs/fs-remove-all]
	// `path` is a SafePath built from validated ids under the data dir
	match fs::remove_dir_all(path.as_str()) {
		Ok(()) => Ok(()),
		Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
		Err(e) => Err(Error::FileSystem(format!("Failed to remove {}: {e}", path.as_str()))),
	}
}

/// Removes one validated file if it exists (idempotent sweep).
pub fn remove_file(path: &SafePath) -> Result<()> {
	// foxguard: ignore[rs/no-path-traversal]
	// validated with SafePath
	match fs::remove_file(path.as_str()) {
		Ok(()) => Ok(()),
		Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
		Err(e) => Err(Error::FileSystem(format!("Failed to remove {}: {e}", path.as_str()))),
	}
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
	Path::new(path.as_str()).parent().and_then(|p| SafePath::new(&p.to_string_lossy()).ok())
}

/// Validates and normalizes a relative path (model-supplied or from a URL):
/// components only, `..` and `.` resolved without touching the filesystem,
/// traversal above the root rejected, leading slashes stripped. The result is
/// safe to join with any base directory.
pub fn validate_relative(file_path: &str) -> Result<RelativePath> {
	// foxguard: ignore[rs/no-path-traversal]
	// user input is validated (components normalized) before returning
	// a leading slash means "relative to the base", never "absolute": a
	// model-supplied "/etc/passwd" must not escape the base directory
	RelativePath::try_new(file_path)
}

/// Constructs a safe path by joining `base` and `file_path` and normalizing it.
/// It prevents directory traversal attacks by ensuring the normalized result
/// stays inside `base` component-wise (a sibling string prefix such as
/// `/data/user1` vs `/data/user10` is not inside it). It does not require the
/// file to exist.
pub fn safe_path(base: &str, file_path: &str) -> Result<SafePath> {
	// `file_path` is often user input (validated model/URL paths): it is
	// normalized and confined to `base` here. A leading slash in `file_path`
	// means "relative to the base", because `Path::join` would otherwise drop
	// the base entirely on an absolute input.
	let base = SafePath::new(base)?;
	// foxguard: ignore[rs/no-path-traversal]
	// `base` was normalized through SafePath; this line is part of the
	// component-aware containment defense below
	let base_path = Path::new(base.as_str());
	let joined = base_path.join(file_path.trim_start_matches('/'));
	let candidate = SafePath::new(&joined.to_string_lossy())?;
	// foxguard: ignore[rs/no-path-traversal]
	// the candidate is normalized and rejected unless it is inside `base_path`
	if !Path::new(candidate.as_str()).starts_with(base_path) {
		return Err(Error::FileSystem("Path escapes the base directory".to_string()));
	}
	Ok(candidate)
}

/// Media type of stored bytes for serving: byte-sniffing first, then a
/// filename-extension fallback for types the sniffer does not cover, then a
/// generic default.
pub fn sniff_media_type(bytes: &[u8], relative: &str) -> ServeMediaType {
	if let Some(media) = image_processing::sniff(bytes) {
		return ServeMediaType::from(media);
	}
	let extension = relative.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
	match extension.as_str() {
		"txt" | "md" | "csv" | "json" | "rs" | "ts" | "js" | "py" | "html" | "css" | "toml"
		| "yaml" | "yml" => ServeMediaType::Text,
		"pdf" => ServeMediaType::Pdf,
		"zip" => ServeMediaType::Zip,
		"svg" => ServeMediaType::Svg,
		"mp3" => ServeMediaType::Audio,
		"mp4" => ServeMediaType::Video,
		_ => ServeMediaType::OctetStream,
	}
}
