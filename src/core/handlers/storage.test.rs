use super::{StorageLimits, UserStorage};
use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		chat::conversations::StoredBytes,
		filesystem::{RelativePath, SafePath, StorageEntries},
	},
	utils::TestDir,
};
use std::sync::{Arc, Barrier};

fn limits(max_bytes: u64, max_entries: u64) -> StorageLimits {
	StorageLimits::new(StoredBytes::new(max_bytes), StorageEntries::new(max_entries))
}

fn temp_storage(name: &str, storage_limits: StorageLimits) -> Result<(TestDir, UserStorage)> {
	let dir = TestDir::named(name)?;
	let root = SafePath::new(dir.path_str().as_ref())?;
	let storage = UserStorage::from_root(UserId::new(), root).with_limits(storage_limits);
	Ok((dir, storage))
}

fn rel(path: &str) -> RelativePath {
	RelativePath::try_new(path).expect("test relative path")
}

fn write(storage: &UserStorage, path: &str, content: &[u8]) -> Result<()> {
	storage.with_lock(|guard| {
		guard.write_file(&rel(path), content)?;
		Ok(())
	})
}

#[test]
fn quota_counts_bytes_and_entries_with_replacement_deltas() -> Result<()> {
	let (_dir, storage) = temp_storage("frammy-storage-bytes", limits(10, 3))?;

	write(&storage, "a.txt", b"123456")?;
	write(&storage, "b.txt", b"1234")?;
	assert!(matches!(write(&storage, "c.txt", b"1"), Err(Error::Upload(_))));

	// replacing counts only the growth, so shrinking and same-size overwrites
	// still fit near the boundary
	assert!(matches!(write(&storage, "a.txt", b"1234567"), Err(Error::Upload(_))));
	write(&storage, "a.txt", b"12345")?;
	write(&storage, "b.txt", b"12345")?;
	write(&storage, "a.txt", b"12345")?;

	// ancestor directories count toward the entry cap too
	assert!(matches!(write(&storage, "dir/c.txt", b""), Err(Error::Upload(_))));

	let (_dir2, roomier) = temp_storage("frammy-storage-entries", limits(100, 4))?;
	write(&roomier, "a.txt", b"x")?;
	write(&roomier, "b.txt", b"x")?;
	write(&roomier, "dir/c.txt", b"x")?;
	assert!(matches!(write(&roomier, "d.txt", b"x"), Err(Error::Upload(_))));
	// overwriting an existing file does not consume another entry
	write(&roomier, "a.txt", b"y")?;
	Ok(())
}

#[test]
fn deleting_frees_bytes_and_entries_for_the_next_mutation() -> Result<()> {
	let (_dir, storage) = temp_storage("frammy-storage-delete", limits(5, 10))?;

	write(&storage, "a.txt", b"12345")?;
	assert!(matches!(write(&storage, "b.txt", b"1"), Err(Error::Upload(_))));

	storage.with_lock(|guard| guard.delete_file(&rel("a.txt")))?;
	write(&storage, "b.txt", b"1")?;
	assert!(!storage.with_lock(|guard| guard.dir().exists(&rel("a.txt")))?);
	Ok(())
}

#[test]
fn an_existing_over_limit_tree_allows_shrinking_but_not_growth() -> Result<()> {
	let dir = TestDir::named("frammy-storage-over-limit")?;
	std::fs::write(dir.path().join("a.txt"), b"12345678")?;
	let root = SafePath::new(dir.path_str().as_ref())?;
	let storage = UserStorage::from_root(UserId::new(), root).with_limits(limits(5, 10));

	// a zero-byte new file adds an entry and is rejected while over the limit
	assert!(matches!(write(&storage, "b.txt", b""), Err(Error::Upload(_))));
	// shrinking the oversized file has a negative net delta and is allowed
	write(&storage, "a.txt", b"1234")?;
	// growing it past the limit is rejected
	assert!(matches!(write(&storage, "a.txt", b"123456789"), Err(Error::Upload(_))));
	Ok(())
}

#[test]
fn concurrent_writers_near_the_quota_serialize() -> Result<()> {
	let (_dir, storage) = temp_storage("frammy-storage-race", limits(10, 100))?;
	let barrier = Arc::new(Barrier::new(2));
	let mut handles = Vec::new();
	for path in ["a.txt", "b.txt"] {
		let storage = storage.clone();
		let barrier = Arc::clone(&barrier);
		handles.push(std::thread::spawn(move || -> Result<()> {
			barrier.wait();
			write(&storage, path, b"123456")
		}));
	}

	let mut ok = 0;
	let mut over_quota = 0;
	for handle in handles {
		match handle.join().expect("writer thread") {
			Ok(()) => ok += 1,
			Err(Error::Upload(_)) => over_quota += 1,
			Err(other) => return Err(other),
		}
	}
	assert_eq!(ok, 1);
	assert_eq!(over_quota, 1);

	let used = storage.with_lock(|guard| Ok(guard.used_bytes()))?;
	assert!(used.value() <= 10);
	Ok(())
}
