//! Filesystem: the confined file operations and path validation.

pub mod confined;

use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		chat::conversations::{ServeMediaType, StoredBytes},
		config::DataDir,
		filesystem::{RelativePath, SafePath},
	},
	services::image_processing,
};
use chrono::{DateTime, Utc};
pub use confined::{ConfinedDir, ConfinedEntry, ConfinedMetadata, EntryKind};
use std::path::Path;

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

/// The confined handle for the parent directory of a trusted single-file
/// path, plus its validated file name. Used for store files and keyfiles that
/// live directly in the data directory.
pub fn open_parent_of(file_path: &SafePath) -> Result<(ConfinedDir, RelativePath)> {
	// foxguard: ignore[rs/no-path-traversal]
	// `file_path` is a trusted SafePath (config-built store/key file); the
	// parent is opened ambiently as a bootstrap root and the file name is
	// resolved relative to that handle below
	let path = Path::new(file_path.as_str());
	let parent = path.parent().ok_or_else(|| {
		Error::FileSystem(format!("{} has no parent directory", file_path.as_str()))
	})?;
	let name = path
		.file_name()
		.and_then(|name| name.to_str())
		.ok_or_else(|| Error::FileSystem(format!("{} has no file name", file_path.as_str())))?;
	let parent_str = parent.to_str().ok_or_else(|| {
		Error::FileSystem(format!("{} has a non-UTF-8 parent", file_path.as_str()))
	})?;
	let parent_safe = SafePath::new(parent_str)?;
	let dir = ConfinedDir::open_trusted(&parent_safe)?;
	Ok((dir, RelativePath::try_new(name)?))
}

/// Total bytes of regular files under `base`, stopping once the sum passes
/// `limit`. Symlinks are skipped; a missing base directory is 0 bytes.
pub fn dir_size_bytes(base: &SafePath, limit: u64) -> Result<u64> {
	let Some(root) = ConfinedDir::try_open_trusted(base)? else {
		return Ok(0);
	};
	let mut total = 0u64;
	let mut stack = vec![root];
	while let Some(dir) = stack.pop() {
		if total > limit {
			break;
		}
		for entry in dir.entries()? {
			match entry.kind {
				EntryKind::Dir => {
					let child = dir.open_dir(&entry.name)?;
					stack.push(child);
				},
				EntryKind::File => {
					total = total.saturating_add(entry.len);
					if total > limit {
						return Ok(total);
					}
				},
				EntryKind::Symlink | EntryKind::Other => {},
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

/// Creates a trusted root directory if missing, with private `0700`
/// permissions. This is a bootstrap operation for roots derived from ids or
/// operator config, never for untrusted paths.
pub fn create_root_dir(path: &SafePath) -> Result<()> {
	ConfinedDir::open_or_create_trusted(path).map(|_| ())
}

/// Creates `path` under a trusted root, with private `0700` permissions.
pub fn create_dir_under(root: &SafePath, path: &RelativePath) -> Result<()> {
	let dir = ConfinedDir::open_or_create_trusted(root)?;
	dir.create_dir_all(path)
}

/// Replaces a file under `root` at a validated relative path: missing parent
/// directories are created with `0700` and the content is written atomically
/// with private `0600` permissions.
pub fn write_file_under(root: &SafePath, path: &RelativePath, content: &[u8]) -> Result<()> {
	let dir = ConfinedDir::open_or_create_trusted(root)?;
	if let Some(parent) = path.parent() {
		dir.create_dir_all(&parent)?;
	}
	dir.write_atomic(path, content)
}

/// Whether `path` exists under `root`, rejecting symlinked parent
/// components.
pub fn exists_under(root: &SafePath, path: &RelativePath) -> Result<bool> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.exists(path)
}

/// Metadata for a regular file under `root`; rejects symlinks and
/// non-regular files.
pub fn regular_metadata_under(root: &SafePath, path: &RelativePath) -> Result<ConfinedMetadata> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.regular_metadata(path)
}

/// Last modification time of a regular file under `root`.
pub fn modified_under(root: &SafePath, path: &RelativePath) -> Result<DateTime<Utc>> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.modified(path)
}

/// Reads at most `max_bytes` from a regular file under `root`.
pub fn read_regular_under(root: &SafePath, path: &RelativePath, max_bytes: u64) -> Result<Vec<u8>> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.read_bounded(path, max_bytes)
}

/// Reads at most `max_bytes` from the start of a regular file under `root`.
pub fn read_prefix_under(
	root: &SafePath,
	path: &RelativePath,
	max_bytes: usize,
) -> Result<Vec<u8>> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.read_prefix(path, max_bytes)
}

/// UTF-8 content of a regular file under `root`, bounded by `max_bytes`.
pub fn read_utf8_under(root: &SafePath, path: &RelativePath, max_bytes: u64) -> Result<String> {
	let bytes = read_regular_under(root, path, max_bytes)?;
	String::from_utf8(bytes)
		.map_err(|_| Error::FileSystem(format!("{} is not UTF-8", path.as_str())))
}

/// Renames one regular file inside the same trusted root, atomically
/// replacing a regular destination when present.
pub fn rename_under(root: &SafePath, from: &RelativePath, to: &RelativePath) -> Result<()> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.rename(from, to)
}

/// Removes one regular file under `root` if it exists (idempotent sweep).
pub fn remove_file_under(root: &SafePath, path: &RelativePath) -> Result<()> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.remove_file(path)
}

/// Removes a directory tree under `root` without following symlinks. Missing
/// trees are already the goal (idempotent purge).
pub fn remove_dir_tree_under(root: &SafePath, path: &RelativePath) -> Result<()> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.remove_dir_all(path)
}

/// Removes an empty directory under `root` if it exists.
pub fn remove_empty_dir_under(root: &SafePath, path: &RelativePath) -> Result<()> {
	let dir = ConfinedDir::open_trusted(root)?;
	dir.remove_empty_dir(path)
}

/// Recursively lists regular files under `base`, each as a validated path
/// relative to `base` plus its byte size. Dot entries and symlinks are
/// skipped; the walk stops once `max_entries` files are collected. A missing
/// base directory lists as empty.
pub fn list_regular_files(base: &SafePath, max_entries: usize) -> Result<Vec<(RelativePath, u64)>> {
	let Some(root) = ConfinedDir::try_open_trusted(base)? else {
		return Ok(Vec::new());
	};
	list_regular_files_from(&root, max_entries)
}

/// [`list_regular_files`] for an already-open directory handle; paths are
/// relative to that handle.
pub fn list_regular_files_from(
	dir: &ConfinedDir,
	max_entries: usize,
) -> Result<Vec<(RelativePath, u64)>> {
	let mut files = Vec::new();
	// (open directory handle, its path relative to the starting handle)
	let mut stack = vec![(dir.try_clone()?, String::new())];
	while let Some((dir, prefix)) = stack.pop() {
		if files.len() >= max_entries {
			break;
		}
		for entry in dir.entries()? {
			if files.len() >= max_entries {
				break;
			}
			let name = entry.name.as_str();
			if name.starts_with('.') {
				continue;
			}
			let relative = if prefix.is_empty() {
				name.to_string()
			} else {
				format!("{prefix}/{name}")
			};
			match entry.kind {
				EntryKind::Dir => {
					let child = dir.open_dir(&entry.name)?;
					stack.push((child, relative));
				},
				EntryKind::File => {
					files.push((RelativePath::try_new(&relative)?, entry.len));
				},
				EntryKind::Symlink | EntryKind::Other => {},
			}
		}
	}
	files.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
	Ok(files)
}

/// Serves a regular file confined under `base`: validates `raw_path` as a
/// relative path, reads the file (symlinks and non-regular files rejected,
/// size checked before reading), and sniffs its media type. The filename is
/// the last path segment made header-safe.
pub struct ServedFile {
	pub bytes: Vec<u8>,
	pub media_type: ServeMediaType,
	pub filename: String,
}

pub fn serve_file_under(base: &SafePath, raw_path: &str, max_bytes: u64) -> Result<ServedFile> {
	let relative = validate_relative(raw_path)?;
	let dir = ConfinedDir::open_trusted(base)?;
	let bytes = dir.read_bounded(&relative, max_bytes)?;
	let name = relative.as_str();

	Ok(ServedFile {
		media_type: sniff_media_type(&bytes, name),
		filename: sanitize_filename(name.rsplit('/').next().unwrap_or(name)),
		bytes,
	})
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
/// file to exist. This is lexical path construction for trusted roots; actual
/// confinement comes from resolving relative paths through a [`ConfinedDir`].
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
