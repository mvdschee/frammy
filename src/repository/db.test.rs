use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::chat::compaction::MIN_RETURNS,
		models::{
			chat::{
				compaction::{Compaction, MomentKind},
				conversations::Conversation,
			},
			filesystem::SafePath,
			settings::InstanceSettings,
		},
	},
	repository::schemas::{
		COMPACTIONS_INSERT, COMPACTIONS_LATEST_BY_CONVERSATION, CONVERSATIONS_INSERT,
		CONVERSATIONS_LIST_COMPACTION_CANDIDATES, MESSAGES_INSERT, USERS_COUNT,
		USERS_INSERT_FIRST_ADMIN, WHITELIST_ADD, WHITELIST_CONTAINS,
	},
	utils::TestDir,
};
use rusqlite::Row;
use std::path::Path;

use super::{Database, DbValue};

// test helper type at file top of the test module (structure rules §6)
struct Count(i64);

impl TryFrom<&Row<'_>> for Count {
	type Error = Error;

	fn try_from(row: &Row<'_>) -> Result<Self> {
		Ok(Count(row.get(0)?))
	}
}

/// SafePath pair the way config builds them, inside the temp data dir
fn temp_paths(dir: &Path) -> Result<(SafePath, SafePath)> {
	let dir_str = dir
		.to_str()
		.ok_or_else(|| Error::Config(format!("non-utf8 temp dir: {}", dir.display())))?;
	Ok((
		SafePath::new(&format!("{}/{}", dir_str, STORE_DB_FILE))?,
		SafePath::new(&format!("{}/{}", dir_str, STORE_KEY_FILE))?,
	))
}

#[test]
fn open_creates_keyfile_and_schema() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-schema").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;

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
	let dir = TestDir::named("frammy-db-test-reopen").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;

	{
		let db = Database::open(&db_path, &key_path).unwrap();
		db.execute(WHITELIST_ADD, vec![DbValue::Text("a@b.co".to_string())]).unwrap();
	}

	// the file on disk must not be plaintext SQLite
	let header = std::fs::read(db_path.as_str()).unwrap();
	assert_ne!(&header[..16], b"SQLite format 3\0");

	// reopening with the same keyfile reads the data back
	let db = Database::open(&db_path, &key_path).unwrap();
	let count: Option<Count> =
		db.get_record(WHITELIST_CONTAINS, vec![DbValue::Text("a@b.co".to_string())]).unwrap();
	assert_eq!(count.unwrap().0, 1);

	Ok(())
}

#[test]
fn wrong_keyfile_fails_open() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-wrongkey").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;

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
	let dir = TestDir::named("frammy-db-test-first-admin").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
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
	assert_eq!(db.execute(USERS_INSERT_FIRST_ADMIN, admin("1", "a@b.co"))?, 1);
	assert_eq!(db.execute(USERS_INSERT_FIRST_ADMIN, admin("2", "c@d.co"))?, 0);
	assert_eq!(db.count(USERS_COUNT, &[])?, 1);

	Ok(())
}

/// Runs one migration batch the way migrate() does.
fn run_migration(conn: &rusqlite::Connection, sql: &str, version: usize) -> Result<()> {
	conn.execute_batch(&format!("BEGIN; {} PRAGMA user_version = {}; COMMIT;", sql, version))?;
	Ok(())
}

#[test]
fn migration_0010_folds_the_settings_blob_and_moves_the_preselected_defaults() -> Result<()> {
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
	assert_eq!(openrouter.task_model.as_ref().unwrap().as_str(), "openai/gpt-4o-mini");
	let anthropic = doc.providers.iter().find(|p| p.provider.as_str() == "anthropic").unwrap();
	assert!(anthropic.models.is_empty());
	assert_eq!(anthropic.task_model, None);
	assert_eq!(anthropic.default_model, None);
	assert_eq!(doc.default_model.as_ref().unwrap().model.as_str(), "openai/gpt-4o-mini");
	assert_eq!(openrouter.default_model.as_ref().unwrap().as_str(), "openai/gpt-4.1");
	Ok(())
}

/// Seeds one conversation row (id, updated_at; everything else filler) and
/// returns its id.
fn seed_conversation(db: &Database, id: &str, created_at: &str, updated_at: &str) -> Result<()> {
	db.execute(
		CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
			DbValue::Text(String::new()),
			DbValue::Text("openrouter".to_string()),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Text(created_at.to_string()),
			DbValue::Text(updated_at.to_string()),
		],
	)?;
	Ok(())
}

/// Seeds one message row (id, conversation_id, role, created_at).
fn seed_message(
	db: &Database,
	id: &str,
	conversation_id: &str,
	role: &str,
	created_at: &str,
) -> Result<()> {
	db.execute(
		MESSAGES_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text(role.to_string()),
			DbValue::Text("content".to_string()),
			DbValue::Text(String::new()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(created_at.to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
		],
	)?;
	Ok(())
}

#[test]
fn compaction_candidates_select_stale_assistant_last_conversations() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-compaction-candidates").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();

	// stale + assistant-last + enough returns → candidate; stale + user-last →
	// not; fresh → not.
	seed_conversation(
		&db,
		"aaaaaaaa-0000-0000-0000-000000000001",
		"2026-05-30T00:00:00+00:00",
		"2026-05-30T00:00:00+00:00",
	)?;
	seed_conversation(
		&db,
		"aaaaaaaa-0000-0000-0000-000000000002",
		"2026-05-29T00:00:00+00:00",
		"2026-05-29T00:00:00+00:00",
	)?;
	seed_conversation(
		&db,
		"aaaaaaaa-0000-0000-0000-000000000003",
		"2026-06-02T00:00:00+00:00",
		"2026-06-02T00:00:00+00:00",
	)?;
	seed_message(
		&db,
		"aaaaaaaa-1000-0000-0000-000000000001",
		"aaaaaaaa-0000-0000-0000-000000000001",
		"user",
		"2026-05-30T00:00:00+00:00",
	)?;
	seed_message(
		&db,
		"aaaaaaaa-1000-0000-0000-000000000002",
		"aaaaaaaa-0000-0000-0000-000000000001",
		"assistant",
		"2026-05-30T00:00:01+00:00",
	)?;
	seed_message(
		&db,
		"aaaaaaaa-1000-0000-0000-000000000003",
		"aaaaaaaa-0000-0000-0000-000000000002",
		"assistant",
		"2026-05-29T00:00:00+00:00",
	)?;
	seed_message(
		&db,
		"aaaaaaaa-1000-0000-0000-000000000004",
		"aaaaaaaa-0000-0000-0000-000000000002",
		"user",
		"2026-05-29T00:00:01+00:00",
	)?;
	seed_message(
		&db,
		"aaaaaaaa-1000-0000-0000-000000000005",
		"aaaaaaaa-0000-0000-0000-000000000003",
		"assistant",
		"2026-06-02T00:00:00+00:00",
	)?;

	// One return is not enough, even for a stale assistant-last conversation:
	// the gate is the compaction minimum (conv 1), and enough returns do not
	// bypass the turn gate (conv 2, whose last message is the user's).
	let bump = "UPDATE conversations SET returns = ?1 WHERE id = ?2";
	db.execute(
		bump,
		vec![
			DbValue::Integer(1),
			DbValue::Text("aaaaaaaa-0000-0000-0000-000000000001".to_string()),
		],
	)?;
	db.execute(
		bump,
		vec![
			DbValue::Integer(2),
			DbValue::Text("aaaaaaaa-0000-0000-0000-000000000002".to_string()),
		],
	)?;

	let min_returns = MIN_RETURNS;
	let params = |limit: i64| -> Vec<DbValue> {
		vec![
			DbValue::Text("2026-06-01T00:00:00+00:00".to_string()),
			DbValue::Integer(limit),
			DbValue::Integer(min_returns),
		]
	};
	let query = || -> Result<Vec<Conversation>> {
		db.get_records(CONVERSATIONS_LIST_COMPACTION_CANDIDATES, params(10))
	};

	let candidates: Vec<Conversation> = query()?;
	assert!(candidates.is_empty());

	// The second return makes the stale, assistant-last conversation a
	// candidate; the limit bounds the list.
	db.execute(
		bump,
		vec![
			DbValue::Integer(2),
			DbValue::Text("aaaaaaaa-0000-0000-0000-000000000001".to_string()),
		],
	)?;
	let candidates: Vec<Conversation> = query()?;
	let ids: Vec<String> = candidates.iter().map(|c| c.id.to_string()).collect();
	assert_eq!(ids, vec!["aaaaaaaa-0000-0000-0000-000000000001"]);

	let limited: Vec<Conversation> =
		db.get_records(CONVERSATIONS_LIST_COMPACTION_CANDIDATES, params(0))?;
	assert!(limited.is_empty());
	Ok(())
}

#[test]
fn compaction_rows_round_trip_and_latest_wins() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-compaction-rows").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let conversation_id = "aaaaaaaa-0000-0000-0000-000000000001";

	let insert = |id: &str, created_at: &str, covered_through: Option<&str>| {
		db.execute(
			COMPACTIONS_INSERT,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text(conversation_id.to_string()),
				DbValue::Text("GOAL: x".to_string()),
				DbValue::Text(
					r#"[{"kind":"decision","text":"chose sqlite","message_ref":null}]"#.to_string(),
				),
				DbValue::Integer(100),
				DbValue::Integer(40),
				DbValue::Text("openai/gpt-4o-mini".to_string()),
				covered_through.map_or(DbValue::Null, |id| DbValue::Text(id.to_string())),
				DbValue::Text(created_at.to_string()),
			],
		)
	};

	// Two runs: the latest (max created_at) is what the history injection reads.
	insert("aaaaaaaa-2000-0000-0000-000000000001", "2026-05-31T00:00:00+00:00", None)?;
	insert(
		"aaaaaaaa-2000-0000-0000-000000000002",
		"2026-06-01T00:00:00+00:00",
		Some("aaaaaaaa-1000-0000-0000-000000000001"),
	)?;

	let latest: Option<Compaction> = db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string())],
	)?;
	let latest = latest.expect("a compaction row");
	assert_eq!(latest.id.to_string(), "aaaaaaaa-2000-0000-0000-000000000002");
	assert_eq!(latest.summary.as_str(), "GOAL: x");
	assert_eq!(latest.key_moments.len(), 1);
	assert_eq!(latest.key_moments[0].kind, MomentKind::Decision);
	assert_eq!(latest.tokens_before.value(), 100);
	assert_eq!(latest.tokens_after.value(), 40);
	assert_eq!(
		latest.covered_through.map(|id| id.to_string()),
		Some("aaaaaaaa-1000-0000-0000-000000000001".to_string())
	);

	// Another conversation reads nothing.
	let none: Option<Compaction> =
		db.get_record(COMPACTIONS_LATEST_BY_CONVERSATION, vec![DbValue::Text("b".to_string())])?;
	assert!(none.is_none());
	Ok(())
}
