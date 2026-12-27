use crate::{
	Error, Result,
	config::{DIR_PERMISSION, FILE_PERMISSION},
	core::models::filesystem::{RelativePath, SafePath},
};
use cap_std::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use cap_std::{
	ambient_authority,
	fs::{Dir, DirBuilder, OpenOptions, Permissions},
};
use chrono::{DateTime, Utc};
use std::io::{Read, Write};

pub struct ConfinedDir(Dir);

pub struct ConfinedFile(cap_std::fs::File);

#[derive(Debug, Clone)]
pub struct ConfinedMetadata(cap_std::fs::Metadata);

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
}

impl ConfinedDir {
	/// Opens a trusted absolute root directory. This is the only
	/// ambient-authority operation; callers must pass a root derived from
	/// operator configuration or built under one.
	pub fn open_trusted(root: &SafePath) -> Result<Self> {
		let root_str = root.as_str();
		if !root_str.starts_with('/') {
			return Err(Error::FileSystem("Confined root must be an absolute path".to_string()));
		}
		Dir::open_ambient_dir(root_str, ambient_authority())
			.map(ConfinedDir)
			.map_err(|e| Error::FileSystem(format!("Failed to open root {root_str}: {e}")))
	}

	pub fn open_dir(&self, path: &RelativePath) -> Result<Self> {
		if path.as_str().is_empty() {
			return self
				.0
				.try_clone()
				.map(ConfinedDir)
				.map_err(|e| fs_error("open directory", path, e));
		}
		self.0
			.open_dir(path.as_str())
			.map(ConfinedDir)
			.map_err(|e| fs_error("open directory", path, e))
	}

	pub fn create_dir_all(&self, path: &RelativePath) -> Result<()> {
		if path.as_str().is_empty() {
			return Ok(());
		}
		let mut builder = DirBuilder::new();
		builder.recursive(true).mode(DIR_PERMISSION);
		self.0
			.create_dir_with(path.as_str(), &builder)
			.map_err(|e| fs_error("create directory", path, e))
	}

	pub fn write(&self, path: &RelativePath, content: &[u8]) -> Result<()> {
		require_child("write file", path)?;
		let mut options = OpenOptions::new();
		options.write(true).create(true).truncate(true).mode(FILE_PERMISSION);
		let mut file = self
			.0
			.open_with(path.as_str(), &options)
			.map_err(|e| fs_error("open file for writing", path, e))?;
		file.set_permissions(Permissions::from_mode(FILE_PERMISSION))
			.map_err(|e| fs_error("set permissions", path, e))?;
		file.write_all(content).map_err(|e| fs_error("write file", path, e))?;
		Ok(())
	}

	pub fn open_file(&self, path: &RelativePath) -> Result<ConfinedFile> {
		require_child("open file", path)?;
		self.0.open(path.as_str()).map(ConfinedFile).map_err(|e| fs_error("open file", path, e))
	}

	pub fn read(&self, path: &RelativePath) -> Result<Vec<u8>> {
		let mut file = self.open_file(path)?;
		let mut bytes = Vec::new();
		file.read_to_end(&mut bytes).map_err(|e| fs_error("read file", path, e))?;
		Ok(bytes)
	}

	pub fn read_dir(&self, path: &RelativePath) -> Result<Vec<ConfinedEntry>> {
		let read = if path.as_str().is_empty() {
			self.0.entries()
		} else {
			self.0.read_dir(path.as_str())
		}
		.map_err(|e| fs_error("list directory", path, e))?;
		let mut entries = Vec::new();
		for entry in read {
			let entry = entry.map_err(|e| fs_error("read directory entry", path, e))?;
			let os_name = entry.file_name();
			let Some(name) = os_name.to_str() else {
				continue;
			};
			let file_type =
				entry.file_type().map_err(|e| fs_error("inspect directory entry", path, e))?;
			entries.push(ConfinedEntry {
				name: RelativePath::try_new(name)?,
				kind: kind_of(file_type),
			});
		}
		entries.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
		Ok(entries)
	}

	pub fn rename(&self, from: &RelativePath, to: &RelativePath) -> Result<()> {
		require_child("rename", from)?;
		require_child("rename", to)?;
		self.0.rename(from.as_str(), &self.0, to.as_str()).map_err(|e| {
			Error::FileSystem(format!("Failed to rename {} to {}: {e}", from.as_str(), to.as_str()))
		})
	}

	pub fn remove_file(&self, path: &RelativePath) -> Result<()> {
		require_child("remove file", path)?;
		self.0.remove_file(path.as_str()).map_err(|e| fs_error("remove file", path, e))
	}

	pub fn remove_dir_all(&self, path: &RelativePath) -> Result<()> {
		require_child("remove directory", path)?;
		self.0.remove_dir_all(path.as_str()).map_err(|e| fs_error("remove directory", path, e))
	}

	pub fn metadata(&self, path: &RelativePath) -> Result<ConfinedMetadata> {
		if path.as_str().is_empty() {
			return self
				.0
				.dir_metadata()
				.map(ConfinedMetadata)
				.map_err(|e| fs_error("stat", path, e));
		}
		self.0.metadata(path.as_str()).map(ConfinedMetadata).map_err(|e| fs_error("stat", path, e))
	}

	pub fn symlink_metadata(&self, path: &RelativePath) -> Result<ConfinedMetadata> {
		if path.as_str().is_empty() {
			return self
				.0
				.dir_metadata()
				.map(ConfinedMetadata)
				.map_err(|e| fs_error("stat", path, e));
		}
		self.0
			.symlink_metadata(path.as_str())
			.map(ConfinedMetadata)
			.map_err(|e| fs_error("stat", path, e))
	}

	pub fn exists(&self, path: &RelativePath) -> Result<bool> {
		if path.as_str().is_empty() {
			return Ok(true);
		}
		self.0.try_exists(path.as_str()).map_err(|e| fs_error("check existence", path, e))
	}
}

impl ConfinedFile {
	/// Metadata from the open handle itself, not a fresh lookup by path.
	pub fn metadata(&self) -> Result<ConfinedMetadata> {
		self.0
			.metadata()
			.map(ConfinedMetadata)
			.map_err(|e| Error::FileSystem(format!("Failed to stat open file: {e}")))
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
		Ok(self.0.modified().map(|t| t.into_std().into()).unwrap_or_else(|_| Utc::now()))
	}
}

fn kind_of(file_type: cap_std::fs::FileType) -> EntryKind {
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

fn require_child(action: &str, path: &RelativePath) -> Result<()> {
	if path.as_str().is_empty() {
		return Err(Error::FileSystem(format!("Failed to {action}: path must not be empty")));
	}
	Ok(())
}

#[cfg(test)]
#[path = "confined.test.rs"]
mod tests;
