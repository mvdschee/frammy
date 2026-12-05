use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
};
use rusqlite::Row;
use std::path::PathBuf;

use super::{Database, DbValue};
use crate::core::models::filesystem::SafePath;

// test helper type at file top of the test module (structure rules §6)
struct Count(i64);

impl TryFrom<&Row<'_>> for Count {
	type Error = Error;

	fn try_from(row: &Row<'_>) -> Result<Self> {
		Ok(Count(row.get(0)?))
	}
}

/// a unique temp dir per test, so keyfiles never collide
fn temp_data_dir(name: &str) -> Result<PathBuf> {
	let dir = std::env::temp_dir().join(format!("frammy-db-test-{}-{}", name, std::process::id()));
	let _ = std::fs::remove_dir_all(&dir);
	std::fs::create_dir_all(&dir)?;
	Ok(dir)
}

/// SafePath pair the way config builds them, inside the temp data dir
fn temp_paths(dir: &std::path::Path) -> Result<(SafePath, SafePath)> {
	let dir_str = dir
		.to_str()
		.ok_or_else(|| Error::Config(format!("non-utf8 temp dir: {}", dir.display())))?;
	Ok((
		SafePath::from(format!("{}/{}", dir_str, STORE_DB_FILE)),
		SafePath::from(format!("{}/{}", dir_str, STORE_KEY_FILE)),
	))
}

#[test]
fn open_creates_keyfile_and_schema() -> Result<()> {
	let dir = temp_data_dir("schema")?;
	let (db_path, key_path) = temp_paths(&dir)?;

	let db = Database::open(&db_path, &key_path).unwrap();

	// keyfile exists and holds 64 hex characters
	let key = std::fs::read_to_string(key_path.as_str()).unwrap();
	assert_eq!(key.trim().len(), 64);

	// migrations ran: all three tables are there
	let count: Option<Count> = db
		.get_record(
			"SELECT count(*) FROM sqlite_master WHERE name IN ('users', 'whitelist', 'refresh_tokens')",
			vec![],
		)
		.unwrap();
	assert_eq!(count.unwrap().0, 3);
	Ok(())
}

#[test]
fn reopen_with_keyfile_decrypts() -> Result<()> {
	let dir = temp_data_dir("reopen")?;
	let (db_path, key_path) = temp_paths(&dir)?;

	{
		let db = Database::open(&db_path, &key_path).unwrap();
		db.execute(super::super::schemas::WHITELIST_ADD, vec![DbValue::Text("a@b.co".to_string())])
			.unwrap();
	}

	// the file on disk must not be plaintext SQLite
	let header = std::fs::read(db_path.as_str()).unwrap();
	assert_ne!(&header[..16], b"SQLite format 3\0");

	// reopening with the same keyfile reads the data back
	let db = Database::open(&db_path, &key_path).unwrap();
	let count: Option<Count> = db
		.get_record(
			super::super::schemas::WHITELIST_CONTAINS,
			vec![DbValue::Text("a@b.co".to_string())],
		)
		.unwrap();
	assert_eq!(count.unwrap().0, 1);

	std::fs::remove_dir_all(&dir)?;
	Ok(())
}

#[test]
fn wrong_keyfile_fails_open() -> Result<()> {
	let dir = temp_data_dir("wrongkey")?;
	let (db_path, key_path) = temp_paths(&dir)?;

	{
		Database::open(&db_path, &key_path).unwrap();
	}

	// replace the key with a different valid one: the DB can't be opened with it
	std::fs::write(key_path.as_str(), "0".repeat(64)).unwrap();
	assert!(Database::open(&db_path, &key_path).is_err());
	Ok(())
}
