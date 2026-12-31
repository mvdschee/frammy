//! Shared per-account storage mutations: one lock per user, descriptor-relative
//! scans, and byte plus entry quota checks applied atomically with the write.

use crate::{
	Error, Result,
	core::{
		handlers::filesystem::{self, ConfinedDir, EntryKind},
		models::{
			auth::UserId,
			chat::conversations::StoredBytes,
			config::{DataDir, StorageLimits as ConfigLimits},
			filesystem::{RelativePath, SafePath, StorageEntries},
		},
	},
};
use std::{
	collections::HashMap,
	sync::{Arc, LazyLock, Mutex},
};

/// One account's byte and entry quota, derived from the operator's
/// [`ConfigLimits`]. Tests build tighter quotas to exercise boundaries with
/// small fixtures.
#[derive(Clone, Copy)]
pub struct Quota {
	max_bytes: StoredBytes,
	max_entries: StorageEntries,
}

impl Quota {
	pub const fn new(max_bytes: StoredBytes, max_entries: StorageEntries) -> Self {
		Self {
			max_bytes,
			max_entries,
		}
	}

	pub fn from_limits(limits: &ConfigLimits) -> Self {
		Self {
			max_bytes: StoredBytes::new(limits.max_storage_bytes),
			max_entries: StorageEntries::new(limits.max_entries),
		}
	}

	fn max_bytes_value(&self) -> u64 {
		self.max_bytes.value()
	}

	fn max_entries_value(&self) -> u64 {
		self.max_entries.value()
	}
}

/// One account's storage root plus its mutation lock. The root is derived
/// from operator config and the user id; every child write is resolved
/// relative to an opened handle inside [`StorageGuard`].
#[derive(Clone)]
pub struct UserStorage {
	user_id: UserId,
	root: SafePath,
	quota: Quota,
}

impl UserStorage {
	/// The account's storage root under the data directory, bounded by the
	/// operator's limits.
	pub fn for_user(data_dir: &DataDir, user_id: UserId, limits: &ConfigLimits) -> Result<Self> {
		Ok(Self::from_root(
			user_id,
			filesystem::user_root(data_dir, user_id)?,
			Quota::from_limits(limits),
		))
	}

	/// Wraps a trusted account storage root (tests and derived callers) with
	/// an explicit quota.
	pub fn from_root(user_id: UserId, root: SafePath, quota: Quota) -> Self {
		Self {
			user_id,
			root,
			quota,
		}
	}

	pub fn user_id(&self) -> UserId {
		self.user_id
	}

	pub fn root(&self) -> &SafePath {
		&self.root
	}

	/// Expresses an absolute path inside this account's storage as a
	/// validated path relative to the account root.
	pub fn relative_to(&self, path: &SafePath) -> Result<RelativePath> {
		filesystem::relative_to(&self.root, path)
	}

	/// Runs one storage mutation under this account's shared lock. The guard
	/// holds the open account-root handle and the usage totals scanned at
	/// entry; every write through it checks the quota before touching disk
	/// and updates the totals after success.
	pub fn with_lock<T>(&self, action: impl FnOnce(&mut StorageGuard) -> Result<T>) -> Result<T> {
		let lock = lock_for(self.user_id);
		let _guard = lock.lock().map_err(|_| Error::LockPoisoned)?;
		let dir = ConfinedDir::open_or_create_trusted(&self.root)?;
		let usage = scan_usage(&dir, self.quota)?;
		let mut guard = StorageGuard {
			dir,
			usage,
			limits: self.quota,
			root: self.root.clone(),
		};
		action(&mut guard)
	}
}

/// Per-user lock map. Single process operation is explicit; one mutex per
/// account bounds itself to the number of accounts that have written storage.
static USER_STORAGE_LOCKS: LazyLock<Mutex<HashMap<UserId, Arc<Mutex<()>>>>> =
	LazyLock::new(|| Mutex::new(HashMap::new()));

fn lock_for(user_id: UserId) -> Arc<Mutex<()>> {
	let mut locks = USER_STORAGE_LOCKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
	Arc::clone(locks.entry(user_id).or_insert_with(|| Arc::new(Mutex::new(()))))
}

#[derive(Clone, Copy)]
struct StorageUsage {
	bytes: u64,
	entries: u64,
	/// False when the scan stopped early because a total passed its limit.
	exact: bool,
}

/// Scans the account root descriptor-relatively for regular-file bytes and
/// file-plus-directory entry counts. Symlinks and other special entries are
/// never followed or counted; the walk stops once either limit is exceeded.
fn scan_usage(root: &ConfinedDir, quota: Quota) -> Result<StorageUsage> {
	let max_bytes = quota.max_bytes.value();
	let max_entries = quota.max_entries.value();
	let mut usage = StorageUsage {
		bytes: 0,
		entries: 0,
		exact: true,
	};
	let mut stack = vec![root.try_clone()?];
	while let Some(dir) = stack.pop() {
		for entry in dir.entries()? {
			match entry.kind {
				EntryKind::Dir => {
					usage.entries = usage.entries.saturating_add(1);
					stack.push(dir.open_dir(&entry.name)?);
				},
				EntryKind::File => {
					usage.entries = usage.entries.saturating_add(1);
					usage.bytes = usage.bytes.saturating_add(entry.len);
				},
				EntryKind::Symlink | EntryKind::Other => {},
			}
			if usage.bytes > max_bytes || usage.entries > max_entries {
				usage.exact = false;
				return Ok(usage);
			}
		}
	}
	Ok(usage)
}

fn quota_error(quota: &Quota) -> Error {
	Error::Upload(format!(
		"account storage limit reached ({} bytes, {} entries)",
		quota.max_bytes_value(),
		quota.max_entries_value()
	))
}

/// The open account root plus mutation-scoped usage totals. Every helper
/// takes paths relative to the account root, so created ancestor
/// directories count toward the entry cap too.
pub struct StorageGuard {
	dir: ConfinedDir,
	usage: StorageUsage,
	limits: Quota,
	root: SafePath,
}

impl StorageGuard {
	pub fn dir(&self) -> &ConfinedDir {
		&self.dir
	}

	pub fn root(&self) -> &SafePath {
		&self.root
	}

	pub fn used_bytes(&self) -> StoredBytes {
		StoredBytes::new(self.usage.bytes)
	}

	pub fn used_entries(&self) -> StorageEntries {
		StorageEntries::new(self.usage.entries)
	}

	/// Rejects a change that adds `added_*` while replacing/removing
	/// `removed_*`. Exact totals are checked with checked arithmetic; once a
	/// scan already found the account over a limit, only non-growing changes
	/// are allowed.
	fn check_change(
		&self,
		added_bytes: u64,
		removed_bytes: u64,
		added_entries: u64,
		removed_entries: u64,
	) -> Result<(u64, u64)> {
		if self.usage.exact {
			let after_bytes = self
				.usage
				.bytes
				.checked_sub(removed_bytes)
				.and_then(|value| value.checked_add(added_bytes))
				.ok_or_else(|| quota_error(&self.limits))?;
			let after_entries = self
				.usage
				.entries
				.checked_sub(removed_entries)
				.and_then(|value| value.checked_add(added_entries))
				.ok_or_else(|| quota_error(&self.limits))?;
			if after_bytes > self.limits.max_bytes.value()
				|| after_entries > self.limits.max_entries.value()
			{
				return Err(quota_error(&self.limits));
			}
			Ok((after_bytes, after_entries))
		} else {
			if added_bytes > removed_bytes || added_entries > removed_entries {
				return Err(quota_error(&self.limits));
			}
			Ok((self.usage.bytes, self.usage.entries))
		}
	}

	fn missing_dirs(&self, path: &RelativePath, include_last: bool) -> Result<u64> {
		let raw = path.as_str();
		if raw.is_empty() {
			return Ok(0);
		}
		let parts: Vec<&str> = raw.split('/').collect();
		let up_to = if include_last {
			parts.len()
		} else {
			parts.len().saturating_sub(1)
		};
		let mut missing = 0u64;
		for count in 1..=up_to {
			let prefix = RelativePath::try_new(&parts[..count].join("/"))?;
			if !self.dir.exists(&prefix)? {
				missing = missing.saturating_add(1);
			}
		}
		Ok(missing)
	}

	fn existing_file_len(&self, path: &RelativePath) -> Result<Option<u64>> {
		if !self.dir.exists(path)? {
			return Ok(None);
		}
		Ok(Some(self.dir.regular_metadata(path)?.len()))
	}

	/// Atomically replaces (or creates) a file relative to the account root,
	/// charging the replacement delta in bytes and the file plus missing
	/// ancestor directories in entries.
	pub fn write_file(&mut self, path: &RelativePath, content: &[u8]) -> Result<StoredBytes> {
		if path.as_str().is_empty() {
			return Err(Error::FileSystem("Path must not be empty".to_string()));
		}
		let existing = self.existing_file_len(path)?;
		let new_len = content.len() as u64;
		let missing_dirs = self.missing_dirs(path, false)?;
		let added_entries = if existing.is_some() {
			0
		} else {
			1u64.saturating_add(missing_dirs)
		};
		let (after_bytes, after_entries) =
			self.check_change(new_len, existing.unwrap_or(0), added_entries, 0)?;

		if let Some(parent) = path.parent() {
			self.dir.create_dir_all(&parent)?;
		}
		self.dir.write_atomic(path, content)?;
		self.usage.bytes = after_bytes;
		self.usage.entries = after_entries;
		Ok(StoredBytes::new(new_len))
	}

	/// Creates a brand-new file with `create_new` (never replacing an
	/// existing path), charging its bytes and entry.
	pub fn create_file_new(&mut self, path: &RelativePath, content: &[u8]) -> Result<StoredBytes> {
		if path.as_str().is_empty() {
			return Err(Error::FileSystem("Path must not be empty".to_string()));
		}
		if self.dir.exists(path)? {
			return Err(Error::FileSystem(format!(
				"Failed to create {}: already exists",
				path.as_str()
			)));
		}
		let new_len = content.len() as u64;
		let missing_dirs = self.missing_dirs(path, false)?;
		let added_entries = 1u64.saturating_add(missing_dirs);
		let (after_bytes, after_entries) = self.check_change(new_len, 0, added_entries, 0)?;

		if let Some(parent) = path.parent() {
			self.dir.create_dir_all(&parent)?;
		}
		self.dir.create_new(path, content)?;
		self.usage.bytes = after_bytes;
		self.usage.entries = after_entries;
		Ok(StoredBytes::new(new_len))
	}

	/// Creates a directory tree relative to the account root (or validates an
	/// existing one), charging every missing directory entry.
	pub fn create_dir(&mut self, path: &RelativePath) -> Result<()> {
		let missing = self.missing_dirs(path, true)?;
		let (_, after_entries) = self.check_change(0, 0, missing, 0)?;
		self.dir.create_dir_all(path)?;
		self.usage.entries = after_entries;
		Ok(())
	}

	/// Removes one regular file under the account root. Deletes and purges are
	/// always allowed; the shared lock still serializes them with writes.
	pub fn delete_file(&mut self, path: &RelativePath) -> Result<()> {
		self.dir.remove_file(path)
	}

	/// Removes one directory tree under the account root without following
	/// symlinks.
	pub fn delete_dir_tree(&mut self, path: &RelativePath) -> Result<()> {
		self.dir.remove_dir_all(path)
	}

	/// Renames one file under the account root. The shared lock serializes it
	/// with every other account mutation.
	pub fn move_file(&mut self, from: &RelativePath, to: &RelativePath) -> Result<()> {
		self.dir.rename(from, to)
	}

	/// Renames one file under the account root, creating missing destination
	/// parents first. Used by deletes that move into the trash; deletes are
	/// never blocked by the quota, but any created directories count in the
	/// mutation-scoped totals.
	pub fn move_file_creating_parents(
		&mut self,
		from: &RelativePath,
		to: &RelativePath,
	) -> Result<()> {
		let missing = self.missing_dirs(to, false)?;
		if missing > 0 {
			if let Some(parent) = to.parent() {
				self.dir.create_dir_all(&parent)?;
			}
			self.usage.entries = self.usage.entries.saturating_add(missing);
			if self.usage.entries > self.limits.max_entries.value() {
				self.usage.exact = false;
			}
		}
		self.dir.rename(from, to)
	}

	/// Removes one empty directory under the account root. A non-empty or
	/// absent directory is left untouched.
	pub fn delete_empty_dir(&mut self, path: &RelativePath) -> Result<()> {
		if path.as_str().is_empty() || !self.dir.exists(path)? {
			return Ok(());
		}
		if self.dir.is_dir_empty(path)? {
			self.dir.remove_empty_dir(path)?;
		}
		Ok(())
	}
}

#[cfg(test)]
#[path = "storage.test.rs"]
mod tests;
