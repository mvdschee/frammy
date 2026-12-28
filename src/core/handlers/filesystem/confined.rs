use crate::{
	Error, Result,
	config::{DIR_PERMISSION, FILE_PERMISSION},
	core::models::filesystem::{RelativePath, SafePath},
};
use cap_std::fs::{DirBuilderExt, File, FileType, Metadata, OpenOptionsExt, PermissionsExt};
use cap_std::{
	ambient_authority,
	fs::{Dir, DirBuilder, OpenOptions, Permissions},
};
use chrono::{DateTime, Utc};
use std::{
	io::{ErrorKind, Read, Write},
	path::Path,
};
use uuid::Uuid;

pub struct ConfinedDir(Dir);

pub struct ConfinedFile(File);

#[derive(Debug, Clone)]
pub struct ConfinedMetadata(Metadata);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
	File,
	Dir,
	Symlink,
	Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfinedEntry {
	pub name: RelativePath,
	pub kind: EntryKind,
	pub len: u64,
}

impl ConfinedDir {
	/// Opens a trusted absolute root directory. This is the only
	/// ambient-authority operation; callers must pass a root derived from
	/// operator configuration or built under one.
	pub fn open_trusted(root: &SafePath) -> Result<Self> {
		Self::try_open_trusted(root)?.ok_or_else(|| {
			Error::FileSystem(format!("Failed to open root {}: missing", root.as_str()))
		})
	}

	/// Opens a trusted absolute root directory; a missing root is `None`, any
	/// other failure is an error.
	pub fn try_open_trusted(root: &SafePath) -> Result<Option<Self>> {
		let root_str = root.as_str();
		if !root_str.starts_with('/') {
			return Err(Error::FileSystem("Confined root must be an absolute path".to_string()));
		}
		match Dir::open_ambient_dir(root_str, ambient_authority()) {
			Ok(dir) => Ok(Some(ConfinedDir(dir))),
			Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
			Err(e) => Err(Error::FileSystem(format!("Failed to open root {root_str}: {e}"))),
		}
	}

	/// Opens a trusted absolute root directory, creating missing directories
	/// on the way with private `0700` permissions. Missing ancestors are
	/// created from the nearest existing ancestor under a confined handle.
	pub fn open_or_create_trusted(root: &SafePath) -> Result<Self> {
		let root_str = root.as_str();
		if !root_str.starts_with('/') {
			return Err(Error::FileSystem("Confined root must be an absolute path".to_string()));
		}
		if let Some(dir) = Self::try_open_trusted(root)? {
			dir.set_self_permissions(DIR_PERMISSION)?;
			return Ok(dir);
		}

		// foxguard: ignore[rs/no-path-traversal]
		// `root` is a trusted operator-derived SafePath normalized by construction;
		// only its nearest existing ancestor is opened ambiently as a bootstrap root
		let mut current = Path::new(root_str);
		let mut parts: Vec<String> = Vec::new();
		loop {
			let Some(parent) = current.parent() else {
				return Err(Error::FileSystem(format!(
					"Failed to find an existing ancestor for {root_str}"
				)));
			};
			let Some(name) = current.file_name().and_then(|name| name.to_str()) else {
				return Err(Error::FileSystem(format!("Invalid root path {root_str}")));
			};
			if !parent.as_os_str().is_empty() {
				parts.push(name.to_string());
			}

			match Dir::open_ambient_dir(parent, ambient_authority()) {
				Ok(parent_dir) => {
					let relative = if parts.is_empty() {
						RelativePath::try_new(name)?
					} else {
						let suffix = parts.iter().rev().cloned().collect::<Vec<_>>().join("/");
						RelativePath::try_new(&suffix)?
					};
					let parent_dir = ConfinedDir(parent_dir);
					parent_dir.create_dir_all(&relative)?;
					let dir = parent_dir.open_dir(&relative)?;
					dir.set_self_permissions(DIR_PERMISSION)?;
					return Ok(dir);
				},
				Err(e) if e.kind() == ErrorKind::NotFound => {
					current = parent;
				},
				Err(e) => {
					return Err(Error::FileSystem(format!(
						"Failed to open ancestor {}: {e}",
						parent.display()
					)));
				},
			}
		}
	}

	/// Opens a child directory relative to this handle, rejecting symlinked
	/// components. An empty path returns a clone of this handle.
	pub fn open_dir(&self, path: &RelativePath) -> Result<Self> {
		let raw = path.as_str();
		if raw.is_empty() {
			return self.try_clone();
		}
		let mut current = self.try_clone()?;
		for part in raw.split('/') {
			if part.is_empty() || part == "." || part == ".." {
				return Err(Error::FileSystem(format!("Invalid directory path {}", raw)));
			}
			let metadata = current
				.0
				.symlink_metadata(part)
				.map_err(|e| fs_error("open directory", path, e))?;
			if metadata.file_type().is_symlink() {
				return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
			}
			if !metadata.is_dir() {
				return Err(Error::FileSystem(format!("{} is not a directory", path.as_str())));
			}
			current = ConfinedDir(
				current.0.open_dir(part).map_err(|e| fs_error("open directory", path, e))?,
			);
		}
		Ok(current)
	}

	/// Creates `path` and any missing parents with private `0700` mode,
	/// rejecting symlinked or non-directory components. An empty path is the
	/// open directory itself.
	pub fn create_dir_all(&self, path: &RelativePath) -> Result<()> {
		let raw = path.as_str();
		if raw.is_empty() {
			return Ok(());
		}
		let mut current = self.try_clone()?;
		for part in raw.split('/') {
			if part.is_empty() || part == "." || part == ".." {
				return Err(Error::FileSystem(format!(
					"Failed to create directory {}: invalid path",
					path.as_str()
				)));
			}
			match current.0.symlink_metadata(part) {
				Ok(metadata) => {
					if metadata.file_type().is_symlink() {
						return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
					}
					if !metadata.is_dir() {
						return Err(Error::FileSystem(format!(
							"{} is not a directory",
							path.as_str()
						)));
					}
				},
				Err(e) if e.kind() == ErrorKind::NotFound => {
					let mut builder = DirBuilder::new();
					builder.recursive(false).mode(DIR_PERMISSION);
					current
						.0
						.create_dir_with(part, &builder)
						.map_err(|e| fs_error("create directory", path, e))?;
				},
				Err(e) => return Err(fs_error("create directory", path, e)),
			}
			current = ConfinedDir(
				current.0.open_dir(part).map_err(|e| fs_error("create directory", path, e))?,
			);
			current.set_self_permissions(DIR_PERMISSION)?;
		}
		Ok(())
	}

	/// Atomically replaces the file at `path`: writes a same-directory
	/// `create_new` temp file with `0600` permissions and renames it over the
	/// destination. A symlinked or non-regular destination is rejected, and a
	/// failure removes the temp file while leaving the old destination intact.
	pub fn write_atomic(&self, path: &RelativePath, content: &[u8]) -> Result<()> {
		let (parent, name) = self.open_parent(path)?;
		match parent.0.symlink_metadata(&name) {
			Ok(metadata) => {
				if metadata.file_type().is_symlink() {
					return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
				}
				if !metadata.is_file() {
					return Err(Error::FileSystem(format!(
						"{} is not a regular file",
						path.as_str()
					)));
				}
			},
			Err(e) if e.kind() == ErrorKind::NotFound => {},
			Err(e) => return Err(fs_error("write file", path, e)),
		}

		let temp_name = format!(".frammy-tmp-{}", Uuid::new_v4());
		let mut options = OpenOptions::new();
		options.write(true).create_new(true).mode(FILE_PERMISSION);
		let mut file = parent
			.0
			.open_with(&temp_name, &options)
			.map_err(|e| fs_error("write file", path, e))?;
		let written = (|| -> Result<()> {
			file.set_permissions(Permissions::from_mode(FILE_PERMISSION))
				.map_err(|e| fs_error("set permissions", path, e))?;
			file.write_all(content).map_err(|e| fs_error("write file", path, e))?;
			file.sync_data().map_err(|e| fs_error("write file", path, e))?;
			Ok(())
		})();
		drop(file);
		if let Err(e) = written {
			let _ = parent.0.remove_file(&temp_name);
			return Err(e);
		}
		if let Err(e) = parent.0.rename(&temp_name, &parent.0, &name) {
			let _ = parent.0.remove_file(&temp_name);
			return Err(fs_error("write file", path, e));
		}
		Ok(())
	}

	/// Creates a new file with private `0600` permissions and fails when
	/// anything (including a symlink) already exists at `path`.
	pub fn create_new(&self, path: &RelativePath, content: &[u8]) -> Result<()> {
		let (parent, name) = self.open_parent(path)?;
		match parent.0.symlink_metadata(&name) {
			Ok(_) => {
				return Err(Error::FileSystem(format!(
					"Failed to create {}: already exists",
					path.as_str()
				)));
			},
			Err(e) if e.kind() == ErrorKind::NotFound => {},
			Err(e) => return Err(fs_error("create file", path, e)),
		}
		let mut options = OpenOptions::new();
		options.write(true).create_new(true).mode(FILE_PERMISSION);
		let mut file =
			parent.0.open_with(&name, &options).map_err(|e| fs_error("create file", path, e))?;
		file.set_permissions(Permissions::from_mode(FILE_PERMISSION))
			.map_err(|e| fs_error("set permissions", path, e))?;
		file.write_all(content).map_err(|e| fs_error("write file", path, e))?;
		Ok(())
	}

	/// Writes the full content of a regular file, replacing it atomically.
	pub fn write(&self, path: &RelativePath, content: &[u8]) -> Result<()> {
		self.write_atomic(path, content)
	}

	/// Opens a regular file, rejecting symlinked components and non-regular
	/// files before opening so a FIFO or device can never block the read.
	pub fn open_file(&self, path: &RelativePath) -> Result<ConfinedFile> {
		Ok(self.open_regular_file(path)?.0)
	}

	pub fn read(&self, path: &RelativePath) -> Result<Vec<u8>> {
		let (mut file, _) = self.open_regular_file(path)?;
		let mut bytes = Vec::new();
		file.read_to_end(&mut bytes).map_err(|e| fs_error("read file", path, e))?;
		Ok(bytes)
	}

	/// Reads at most `max_bytes` from a regular file. Metadata comes from the
	/// opened handle, and the reader is capped at `max_bytes + 1` so a file
	/// that grows after the metadata check is still rejected.
	pub fn read_bounded(&self, path: &RelativePath, max_bytes: u64) -> Result<Vec<u8>> {
		let (mut file, metadata) = self.open_regular_file(path)?;
		if metadata.len() > max_bytes {
			return Err(Error::FileSystem(format!(
				"{} is {} bytes, over the {max_bytes}-byte limit",
				path.as_str(),
				metadata.len()
			)));
		}
		let bytes = file.read_capped(max_bytes).map_err(|e| match e {
			Error::FileSystem(message) => {
				Error::FileSystem(format!("{}: {message}", path.as_str()))
			},
			other => other,
		})?;
		Ok(bytes)
	}

	/// Reads at most `max_bytes` from a regular file without
	/// rejecting a larger file.
	pub fn read_prefix(&self, path: &RelativePath, max_bytes: usize) -> Result<Vec<u8>> {
		let (mut file, _) = self.open_regular_file(path)?;
		let mut bytes = Vec::with_capacity(max_bytes);
		let mut reader = file.by_ref().take(max_bytes as u64);
		reader.read_to_end(&mut bytes).map_err(|e| fs_error("read file", path, e))?;
		Ok(bytes)
	}

	/// Metadata and a bounded prefix from the same opened regular-file handle.
	pub fn metadata_and_prefix(
		&self,
		path: &RelativePath,
		max_bytes: usize,
	) -> Result<(ConfinedMetadata, Vec<u8>)> {
		let (mut file, metadata) = self.open_regular_file(path)?;
		let bytes = file.read_prefix(max_bytes).map_err(|e| match e {
			Error::FileSystem(message) => {
				Error::FileSystem(format!("{}: {message}", path.as_str()))
			},
			other => other,
		})?;
		Ok((metadata, bytes))
	}

	/// Reads at most `max_bytes` from a regular file, returning `None` when
	/// the opened handle's metadata or a post-open growth check shows the
	/// file exceeds the limit.
	pub fn read_bounded_if_fits(
		&self,
		path: &RelativePath,
		max_bytes: u64,
	) -> Result<Option<Vec<u8>>> {
		let (mut file, metadata) = self.open_regular_file(path)?;
		if metadata.len() > max_bytes {
			return Ok(None);
		}
		file.read_capped_opt(max_bytes).map_err(|e| match e {
			Error::FileSystem(message) => {
				Error::FileSystem(format!("{}: {message}", path.as_str()))
			},
			other => other,
		})
	}

	pub fn read_dir(&self, path: &RelativePath) -> Result<Vec<ConfinedEntry>> {
		let dir = self.open_dir(path)?;
		dir.entries()
	}

	/// Lists this open directory itself.
	pub fn entries(&self) -> Result<Vec<ConfinedEntry>> {
		let read =
			self.0.entries().map_err(|e| fs_error("list directory", &RelativePath::root(), e))?;
		let mut entries = Vec::new();
		for entry in read {
			let entry =
				entry.map_err(|e| fs_error("read directory entry", &RelativePath::root(), e))?;
			let os_name = entry.file_name();
			let Some(name) = os_name.to_str() else {
				continue;
			};
			let file_type = entry
				.file_type()
				.map_err(|e| fs_error("inspect directory entry", &RelativePath::root(), e))?;
			let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
			entries.push(ConfinedEntry {
				name: RelativePath::try_new(name)?,
				kind: kind_of(file_type),
				len,
			});
		}
		entries.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
		Ok(entries)
	}

	pub fn rename(&self, from: &RelativePath, to: &RelativePath) -> Result<()> {
		let (from_parent, from_name) = self.open_parent(from)?;
		let (to_parent, to_name) = self.open_parent(to)?;
		let from_meta =
			from_parent.0.symlink_metadata(&from_name).map_err(|e| fs_error("rename", from, e))?;
		if from_meta.file_type().is_symlink() {
			return Err(Error::FileSystem(format!("{} is a symlink", from.as_str())));
		}
		if !from_meta.is_file() {
			return Err(Error::FileSystem(format!("{} is not a regular file", from.as_str())));
		}
		match to_parent.0.symlink_metadata(&to_name) {
			Ok(metadata) => {
				if metadata.file_type().is_symlink() {
					return Err(Error::FileSystem(format!("{} is a symlink", to.as_str())));
				}
				if !metadata.is_file() {
					return Err(Error::FileSystem(format!(
						"{} is not a regular file",
						to.as_str()
					)));
				}
			},
			Err(e) if e.kind() == ErrorKind::NotFound => {},
			Err(e) => return Err(fs_error("rename", to, e)),
		}
		from_parent.0.rename(&from_name, &to_parent.0, &to_name).map_err(|e| {
			Error::FileSystem(format!("Failed to rename {} to {}: {e}", from.as_str(), to.as_str()))
		})
	}

	/// Removes one regular file if it exists (idempotent sweep). Symlinks and
	/// non-regular files are rejected.
	pub fn remove_file(&self, path: &RelativePath) -> Result<()> {
		let (parent, name) = self.open_parent(path)?;
		match parent.0.symlink_metadata(&name) {
			Ok(metadata) => {
				if metadata.file_type().is_symlink() {
					return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
				}
				if !metadata.is_file() {
					return Err(Error::FileSystem(format!(
						"{} is not a regular file",
						path.as_str()
					)));
				}
				parent.0.remove_file(&name).map_err(|e| fs_error("remove file", path, e))
			},
			Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
			Err(e) => Err(fs_error("remove file", path, e)),
		}
	}

	/// Removes a directory tree without following symlinks. Missing trees are
	/// already the goal (idempotent purge).
	pub fn remove_dir_all(&self, path: &RelativePath) -> Result<()> {
		let (parent, name) = self.open_parent(path)?;
		match parent.0.symlink_metadata(&name) {
			Ok(metadata) => {
				if metadata.file_type().is_symlink() {
					return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
				}
				if !metadata.is_dir() {
					return Err(Error::FileSystem(format!("{} is not a directory", path.as_str())));
				}
				let dir = ConfinedDir(
					parent.0.open_dir(&name).map_err(|e| fs_error("remove directory", path, e))?,
				);
				remove_contents(&dir, path)?;
				parent.0.remove_dir(&name).map_err(|e| fs_error("remove directory", path, e))
			},
			Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
			Err(e) => Err(fs_error("remove directory", path, e)),
		}
	}

	pub fn remove_empty_dir(&self, path: &RelativePath) -> Result<()> {
		let (parent, name) = self.open_parent(path)?;
		match parent.0.symlink_metadata(&name) {
			Ok(metadata) => {
				if metadata.file_type().is_symlink() {
					return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
				}
				if !metadata.is_dir() {
					return Err(Error::FileSystem(format!("{} is not a directory", path.as_str())));
				}
				parent.0.remove_dir(&name).map_err(|e| fs_error("remove directory", path, e))
			},
			Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
			Err(e) => Err(fs_error("remove directory", path, e)),
		}
	}

	pub fn is_dir_empty(&self, path: &RelativePath) -> Result<bool> {
		let dir = self.open_dir(path)?;
		Ok(dir.entries()?.is_empty())
	}

	/// Metadata for a file or directory, rejecting symlinked components. The
	/// final component may be a symlink only through [`Self::symlink_metadata`].
	pub fn metadata(&self, path: &RelativePath) -> Result<ConfinedMetadata> {
		if path.as_str().is_empty() {
			return self
				.0
				.dir_metadata()
				.map(ConfinedMetadata)
				.map_err(|e| fs_error("stat", path, e));
		}
		let metadata = self.symlink_metadata(path)?;
		if metadata.kind() == EntryKind::Symlink {
			return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
		}
		Ok(metadata)
	}

	pub fn regular_metadata(&self, path: &RelativePath) -> Result<ConfinedMetadata> {
		let metadata = self.metadata(path)?;
		if !metadata.is_file() {
			return Err(Error::FileSystem(format!("{} is not a regular file", path.as_str())));
		}
		Ok(metadata)
	}

	pub fn modified(&self, path: &RelativePath) -> Result<DateTime<Utc>> {
		self.regular_metadata(path)?.modified()
	}

	pub fn symlink_metadata(&self, path: &RelativePath) -> Result<ConfinedMetadata> {
		if path.as_str().is_empty() {
			return self
				.0
				.dir_metadata()
				.map(ConfinedMetadata)
				.map_err(|e| fs_error("stat", path, e));
		}
		let (parent, name) = self.open_parent(path)?;
		parent
			.0
			.symlink_metadata(&name)
			.map(ConfinedMetadata)
			.map_err(|e| fs_error("stat", path, e))
	}

	pub fn exists(&self, path: &RelativePath) -> Result<bool> {
		let raw = path.as_str();
		if raw.is_empty() {
			return Ok(true);
		}
		let parts: Vec<&str> = raw.split('/').collect();
		if parts.iter().any(|part| part.is_empty() || *part == "." || *part == "..") {
			return Err(Error::FileSystem(format!("Invalid path {}", raw)));
		}
		let mut current = self.try_clone()?;
		for part in &parts[..parts.len() - 1] {
			match current.0.symlink_metadata(part) {
				Ok(metadata) => {
					if metadata.file_type().is_symlink() {
						return Err(Error::FileSystem(format!("{} is a symlink", raw)));
					}
					if !metadata.is_dir() {
						return Ok(false);
					}
					current = ConfinedDir(
						current
							.0
							.open_dir(part)
							.map_err(|e| fs_error("check existence", path, e))?,
					);
				},
				Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
				Err(e) => return Err(fs_error("check existence", path, e)),
			}
		}
		let name = parts.last().copied().unwrap_or_default();
		match current.0.symlink_metadata(name) {
			Ok(_) => Ok(true),
			Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
			Err(e) => Err(fs_error("check existence", path, e)),
		}
	}

	/// Sets private `0700` permissions on this open directory itself.
	pub fn set_self_permissions(&self, mode: u32) -> Result<()> {
		self.0
			.set_permissions(".", Permissions::from_mode(mode))
			.map_err(|e| Error::FileSystem(format!("Failed to set directory permissions: {e}")))
	}

	/// Sets the permissions of an existing regular file, rejecting symlinks.
	pub fn set_file_permissions(&self, path: &RelativePath, mode: u32) -> Result<()> {
		let (parent, name) = self.open_parent(path)?;
		let metadata =
			parent.0.symlink_metadata(&name).map_err(|e| fs_error("set permissions", path, e))?;
		if metadata.file_type().is_symlink() {
			return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
		}
		if !metadata.is_file() {
			return Err(Error::FileSystem(format!("{} is not a regular file", path.as_str())));
		}
		parent
			.0
			.set_permissions(&name, Permissions::from_mode(mode))
			.map_err(|e| fs_error("set permissions", path, e))
	}

	pub fn try_clone(&self) -> Result<Self> {
		self.0
			.try_clone()
			.map(ConfinedDir)
			.map_err(|e| Error::FileSystem(format!("Failed to clone directory handle: {e}")))
	}

	/// Splits `path` into the handle for its parent directory and the final
	/// component name, rejecting symlinked parents and empty/malformed paths.
	fn open_parent(&self, path: &RelativePath) -> Result<(ConfinedDir, String)> {
		let raw = path.as_str();
		if raw.is_empty() {
			return Err(Error::FileSystem("Path must not be empty".to_string()));
		}
		let parts: Vec<&str> = raw.split('/').collect();
		if parts.iter().any(|part| part.is_empty() || *part == "." || *part == "..") {
			return Err(Error::FileSystem(format!("Invalid path {}", raw)));
		}
		let name = parts[parts.len() - 1].to_string();
		let parent = if parts.len() == 1 {
			self.try_clone()?
		} else {
			let parent_raw = parts[..parts.len() - 1].join("/");
			let parent_rel = RelativePath::try_new(&parent_raw)?;
			self.open_dir(&parent_rel)?
		};
		Ok((parent, name))
	}

	/// Opens a regular file after rejecting symlinked components, symlinked
	/// final components, and non-regular files. Returns the handle and its
	/// own metadata.
	fn open_regular_file(&self, path: &RelativePath) -> Result<(ConfinedFile, ConfinedMetadata)> {
		let (parent, name) = self.open_parent(path)?;
		let metadata =
			parent.0.symlink_metadata(&name).map_err(|e| fs_error("open file", path, e))?;
		if metadata.file_type().is_symlink() {
			return Err(Error::FileSystem(format!("{} is a symlink", path.as_str())));
		}
		if !metadata.is_file() {
			return Err(Error::FileSystem(format!("{} is not a regular file", path.as_str())));
		}
		let file = parent.0.open(&name).map_err(|e| fs_error("open file", path, e))?;
		let handle_metadata = file.metadata().map_err(|e| fs_error("open file", path, e))?;
		if !handle_metadata.is_file() {
			return Err(Error::FileSystem(format!("{} is not a regular file", path.as_str())));
		}
		Ok((ConfinedFile(file), ConfinedMetadata(handle_metadata)))
	}
}

/// Recursively removes the contents of an open directory without following
/// symlinks; symlink entries are unlinked as entries, never traversed.
fn remove_contents(dir: &ConfinedDir, root: &RelativePath) -> Result<()> {
	for entry in dir.entries()? {
		match entry.kind {
			EntryKind::Dir => {
				let child = dir.open_dir(&entry.name)?;
				remove_contents(&child, root)?;
				dir.0
					.remove_dir(entry.name.as_str())
					.map_err(|e| fs_error("remove directory", root, e))?;
			},
			EntryKind::File | EntryKind::Symlink | EntryKind::Other => {
				dir.0
					.remove_file(entry.name.as_str())
					.map_err(|e| fs_error("remove directory", root, e))?;
			},
		}
	}
	Ok(())
}

impl ConfinedFile {
	/// Metadata from the open handle itself, not a fresh lookup by path.
	pub fn metadata(&self) -> Result<ConfinedMetadata> {
		self.0
			.metadata()
			.map(ConfinedMetadata)
			.map_err(|e| Error::FileSystem(format!("Failed to stat open file: {e}")))
	}

	/// Reads at most `max_bytes` from the open file handle itself and detects
	/// content that grew past the limit after the metadata check.
	pub fn read_capped(&mut self, max_bytes: u64) -> Result<Vec<u8>> {
		self.read_capped_opt(max_bytes)?.ok_or_else(|| {
			Error::FileSystem(format!("file grew past the {max_bytes}-byte limit while reading"))
		})
	}

	/// Reads at most `max_bytes` from the open file handle; `None` means the
	/// content grew past the limit while reading.
	pub fn read_capped_opt(&mut self, max_bytes: u64) -> Result<Option<Vec<u8>>> {
		let cap = max_bytes.saturating_add(1);
		let mut bytes = Vec::new();
		let mut reader = Read::by_ref(&mut self.0).take(cap);
		reader
			.read_to_end(&mut bytes)
			.map_err(|e| Error::FileSystem(format!("Failed to read file: {e}")))?;
		if bytes.len() as u64 > max_bytes {
			return Ok(None);
		}
		Ok(Some(bytes))
	}

	/// Reads at most `max_bytes` from the open file handle into `bytes`.
	pub fn read_prefix(&mut self, max_bytes: usize) -> Result<Vec<u8>> {
		let mut bytes = Vec::with_capacity(max_bytes);
		let mut reader = Read::by_ref(&mut self.0).take(max_bytes as u64);
		reader
			.read_to_end(&mut bytes)
			.map_err(|e| Error::FileSystem(format!("Failed to read file: {e}")))?;
		Ok(bytes)
	}
}

impl Read for ConfinedFile {
	fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
		self.0.read(buf)
	}
}

impl ConfinedMetadata {
	pub fn len(&self) -> u64 {
		self.0.len()
	}

	pub fn kind(&self) -> EntryKind {
		kind_of(self.0.file_type())
	}

	pub fn is_file(&self) -> bool {
		self.0.is_file()
	}

	pub fn is_dir(&self) -> bool {
		self.0.is_dir()
	}

	pub fn modified(&self) -> Result<DateTime<Utc>> {
		let time = self
			.0
			.modified()
			.map_err(|e| Error::FileSystem(format!("Failed to read modification time: {e}")))?;
		Ok(time.into_std().into())
	}
}

fn kind_of(file_type: FileType) -> EntryKind {
	if file_type.is_file() {
		EntryKind::File
	} else if file_type.is_dir() {
		EntryKind::Dir
	} else if file_type.is_symlink() {
		EntryKind::Symlink
	} else {
		EntryKind::Other
	}
}

fn fs_error(action: &str, path: &RelativePath, error: std::io::Error) -> Error {
	Error::FileSystem(format!("Failed to {action} {}: {error}", path.as_str()))
}

#[cfg(test)]
#[path = "confined.test.rs"]
mod tests;
