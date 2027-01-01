//! Filesystem: the confined file operations and path validation.

pub mod confined;

use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		chat::conversations::ServeMediaType,
		config::DataDir,
		filesystem::{RelativePath, SafePath},
	},
	services::image_processing,
};
use chrono::{DateTime, Utc};
pub use confined::{ConfinedDir, ConfinedEntry, ConfinedMetadata, EntryKind};
// Re-exported: the compiled-in reference values tests build fixtures from.
pub use crate::core::models::config::{
	MAX_UPLOAD_BYTES, USER_STORAGE_MAX_BYTES, USER_STORAGE_MAX_ENTRIES,
};
use std::path::Path;

/// Rejects content over `max_upload_bytes`; the message is client-safe.
pub fn check_upload_size(content: &[u8], max_upload_bytes: usize) -> Result<()> {
	if content.len() > max_upload_bytes {
		return Err(Error::Upload(format!("file exceeds the {max_upload_bytes}-byte limit")));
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

/// permissions. This is a bootstrap operation for roots derived from ids or
/// operator config, never for untrusted paths.
pub fn create_root_dir(path: &SafePath) -> Result<()> {
	ConfinedDir::open_or_create_trusted(path).map(|_| ())
}

/// Creates one new owner-only file directly under a trusted bootstrap handle;
/// store and keyfile setup only, never per-account storage.
pub fn create_new_bootstrap_file(
	parent: &ConfinedDir,
	name: &RelativePath,
	content: &[u8],
) -> Result<()> {
	parent.create_new(name, content)
}

/// Tightens one bootstrap file to owner-only (0600); store and keyfile setup
/// only, never per-account storage.
pub fn secure_bootstrap_file(parent: &ConfinedDir, name: &RelativePath) -> Result<()> {
	parent.set_file_permissions(name, crate::config::FILE_PERMISSION)
}

/// Replaces a file under `root` at a validated relative path: missing parent
/// directories are created with `0700` and the content is written atomically
/// with private `0600` permissions. Test fixtures only; production account
/// storage writes go through [`crate::core::handlers::storage::UserStorage`].
#[cfg(test)]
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

/// A validated child path relative to a trusted ancestor root. Both inputs
/// are normalized absolute paths; component-wise containment is required.
pub fn relative_to(root: &SafePath, child: &SafePath) -> Result<RelativePath> {
	// foxguard: ignore[rs/no-path-traversal]
	// both values are normalized SafePath inputs; strip_prefix is the
	// component-aware containment check, not a path traversal
	let root_path = Path::new(root.as_str());
	// foxguard: ignore[rs/no-path-traversal]
	// `child` is a normalized SafePath; containment is checked next
	let child_path = Path::new(child.as_str());
	let stripped = child_path
		.strip_prefix(root_path)
		.map_err(|_| Error::FileSystem("path is outside the trusted root".to_string()))?;
	let raw = stripped
		.to_str()
		.ok_or_else(|| Error::FileSystem("relative path is not valid UTF-8".to_string()))?;
	RelativePath::try_new(raw)
}

/// UTF-8 content of a regular file under `root`, bounded by `max_bytes`.
pub fn read_utf8_under(root: &SafePath, path: &RelativePath, max_bytes: u64) -> Result<String> {
	let bytes = read_regular_under(root, path, max_bytes)?;
	String::from_utf8(bytes)
		.map_err(|_| Error::FileSystem(format!("{} is not UTF-8", path.as_str())))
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

/// Modification time of the newest regular file under an already-open
/// directory handle; dot entries and symlinks are skipped like
/// [`list_regular_files_from`], and a directory without regular files is
/// `None`.
pub fn newest_regular_modified_from(
	dir: &ConfinedDir,
	max_entries: usize,
) -> Result<Option<DateTime<Utc>>> {
	let files = list_regular_files_from(dir, max_entries)?;
	let mut newest: Option<DateTime<Utc>> = None;
	for (relative, _) in files {
		let modified = dir.modified(&relative)?;
		newest = Some(match newest {
			Some(current) => current.max(modified),
			None => modified,
		});
	}
	Ok(newest)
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
