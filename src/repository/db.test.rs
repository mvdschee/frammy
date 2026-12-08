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

#[test]
fn first_admin_insert_only_succeeds_on_an_empty_table() -> Result<()> {
	let dir = temp_data_dir("first-admin")?;
	let (db_path, key_path) = temp_paths(&dir)?;
	let db = Database::open(&db_path, &key_path).unwrap();

	let admin = |id: &str, email: &str| {
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(email.to_string()),
			DbValue::Null,
			DbValue::Text("hash".to_string()),
			DbValue::Text("admin".to_string()),
			DbValue::Text("2026-01-01T00:00:00Z".to_string()),
		]
	};

	// The first login creates the admin; a second one inserts nothing.
	assert_eq!(
		db.execute(super::super::schemas::USERS_INSERT_FIRST_ADMIN, admin("1", "a@b.co"))?,
		1
	);
	assert_eq!(
		db.execute(super::super::schemas::USERS_INSERT_FIRST_ADMIN, admin("2", "c@d.co"))?,
		0
	);
	assert_eq!(db.count(super::super::schemas::USERS_COUNT, vec![])?, 1);

	std::fs::remove_dir_all(&dir)?;
	Ok(())
}

/// Runs one migration batch the way migrate() does.
fn run_migration(conn: &rusqlite::Connection, sql: &str, version: usize) -> Result<()> {
	conn.execute_batch(&format!("BEGIN; {} PRAGMA user_version = {}; COMMIT;", sql, version))?;
	Ok(())
}

#[test]
fn migration_0010_folds_the_settings_blob_and_moves_the_preselected_defaults() -> Result<()> {
	use crate::core::models::settings::InstanceSettings;

	let conn = rusqlite::Connection::open_in_memory()?;
	for (index, sql) in super::MIGRATIONS.iter().take(9).enumerate() {
		run_migration(&conn, sql, index + 1)?;
	}

	// Pre-migration state: a scalar blob plus provider rows.
	conn.execute_batch(
		"INSERT INTO instance_kv (key, value) VALUES ('settings', '{\"default_model\":{\"provider\":\"openrouter\",\"model\":\"openai/gpt-4o-mini\",\"effort\":\"medium\"},\"model_defaults\":{\"openrouter\":\"openai/gpt-4.1\"}}');
		INSERT INTO provider_config (provider, enabled, zero_retention, compaction_model, updated_at)
			VALUES ('openrouter', 1, 0, 'openai/gpt-4o-mini', '2026-01-01'), ('anthropic', 0, 1, NULL, '2026-01-01');
		INSERT INTO instance_allowed_models (provider, model) VALUES ('openrouter', 'openai/gpt-4o-mini'), ('openrouter', 'openai/gpt-4.1');",
	)?;

	run_migration(&conn, super::MIGRATIONS[9], 10)?;

	// The tables are gone; the blob parses as the whole document.
	assert_eq!(
		conn.query_row(
			"SELECT count(*) FROM sqlite_master WHERE name IN ('provider_config', 'instance_allowed_models')",
			[],
			|r| r.get::<_, i64>(0),
		)
		.unwrap(),
		0
	);
	let blob: String = conn
		.query_row("SELECT value FROM instance_kv WHERE key = 'settings'", [], |r| r.get(0))
		.unwrap();
	assert!(!blob.contains("model_defaults"));
	let doc: InstanceSettings = serde_json::from_str(&blob).unwrap();

	assert_eq!(doc.providers.len(), 2);
	let openrouter = doc.providers.iter().find(|p| p.provider.as_str() == "openrouter").unwrap();
	assert_eq!(openrouter.models.len(), 2);
	assert!(*openrouter.enabled);
	assert!(!*openrouter.zero_retention);
	assert_eq!(openrouter.compaction_model.as_ref().unwrap().as_str(), "openai/gpt-4o-mini");
	let anthropic = doc.providers.iter().find(|p| p.provider.as_str() == "anthropic").unwrap();
	assert!(anthropic.models.is_empty());
	assert_eq!(anthropic.compaction_model, None);
	assert_eq!(anthropic.default_model, None);
	assert_eq!(doc.default_model.as_ref().unwrap().model.as_str(), "openai/gpt-4o-mini");
	assert_eq!(openrouter.default_model.as_ref().unwrap().as_str(), "openai/gpt-4.1");
	Ok(())
}
