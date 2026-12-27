use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::chat::compaction::MIN_RETURNS,
		models::{
			artifact::artifacts::{Artifact, ArtifactId, ArtifactKind},
			auth::Email,
			chat::{
				compaction::{Compaction, MomentKind},
				conversations::Conversation,
			},
			filesystem::SafePath,
		},
	},
	repository::schemas::{
		ARTIFACTS_FIND_BY_ID, ARTIFACTS_INSERT, COMPACTIONS_INSERT,
		COMPACTIONS_LATEST_BY_CONVERSATION, CONVERSATIONS_FIND_BY_ID, CONVERSATIONS_INSERT,
		CONVERSATIONS_LIST_COMPACTION_CANDIDATES, MESSAGES_INSERT, USERS_COUNT,
		USERS_INSERT_FIRST_ADMIN, WHITELIST_INVITE_UPSERT, WHITELIST_LIST,
	},
	utils::TestDir,
};
use rusqlite::{Row, params_from_iter};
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
		db.execute(
			WHITELIST_INVITE_UPSERT,
			vec![DbValue::Text("a@b.co".to_string()), DbValue::Text("hash".to_string())],
		)
		.unwrap();
	}

	// the file on disk must not be plaintext SQLite
	let header = std::fs::read(db_path.as_str()).unwrap();
	assert_ne!(&header[..16], b"SQLite format 3\0");

	// reopening with the same keyfile reads the data back
	let db = Database::open(&db_path, &key_path).unwrap();
	let whitelist: Vec<Email> = db.get_records(WHITELIST_LIST, vec![]).unwrap();
	assert_eq!(whitelist.len(), 1);
	assert_eq!(whitelist[0].to_string(), "a@b.co");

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

#[test]
fn immediate_transaction_commits_and_reports_affected_rows() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-tx-commit").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();

	let affected = db.with_immediate_transaction(|conn| {
		let first = conn.execute(
			WHITELIST_INVITE_UPSERT,
			params_from_iter(vec![
				DbValue::Text("a@b.co".to_string()),
				DbValue::Text("hash-one".to_string()),
			]),
		)?;
		let second = conn.execute(
			WHITELIST_INVITE_UPSERT,
			params_from_iter(vec![
				DbValue::Text("a@b.co".to_string()),
				DbValue::Text("hash-two".to_string()),
			]),
		)?;
		Ok((first, second))
	})?;

	// An invite upsert reports one affected row on both insert and rotation.
	assert_eq!(affected, (1, 1));
	let whitelist: Vec<Email> = db.get_records(WHITELIST_LIST, vec![])?;
	assert_eq!(whitelist.len(), 1);
	Ok(())
}

#[test]
fn immediate_transaction_rolls_back_on_error() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-tx-rollback").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();

	db.execute(
		WHITELIST_INVITE_UPSERT,
		vec![DbValue::Text("keep@b.co".to_string()), DbValue::Text("hash".to_string())],
	)?;

	let result: Result<()> = db.with_immediate_transaction(|conn| {
		conn.execute(
			WHITELIST_INVITE_UPSERT,
			params_from_iter(vec![
				DbValue::Text("a@b.co".to_string()),
				DbValue::Text("hash".to_string()),
			]),
		)?;
		Err(Error::InvalidCredentials)
	});
	assert!(matches!(result, Err(Error::InvalidCredentials)));

	// the failed transaction's row is gone; the committed row stays
	let whitelist: Vec<Email> = db.get_records(WHITELIST_LIST, vec![])?;
	assert_eq!(whitelist.len(), 1);
	assert_eq!(whitelist[0].to_string(), "keep@b.co");
	Ok(())
}

fn user_version(conn: &rusqlite::Connection) -> Result<u32> {
	Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

#[test]
fn fresh_store_lands_on_the_squashed_baseline() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;

	super::migrate(&conn)?;

	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	let tables: i64 = conn.query_row(
		"SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
		[],
		|r| r.get(0),
	)?;
	assert_eq!(tables, 20);

	// already at the baseline: nothing to apply
	super::migrate(&conn)?;
	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	Ok(())
}

#[test]
fn migration_to_artifacts_preserves_existing_conversations() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;

	// A store at the pre-artifact baseline (version 6), with one conversation
	// written in that schema's shape.
	for (index, sql) in super::MIGRATIONS.iter().take(6).enumerate() {
		conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", index + 1))?;
	}
	let id = "aaaaaaaa-0000-0000-0000-000000000001";
	conn.execute(
		"INSERT INTO conversations (id, user_id, title, provider, model, effort, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
		rusqlite::params![
			id,
			"11111111-1111-1111-1111-111111111111",
			"kept",
			"openrouter",
			"openai/gpt-4o-mini",
			rusqlite::types::Null,
			"2026-05-30T00:00:00+00:00",
			"2026-05-30T00:00:00+00:00",
		],
	)?;
	assert_eq!(user_version(&conn)?, 6);

	super::migrate(&conn)?;

	// One version bump, the old row survives unchanged and reads as a plain chat.
	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	assert_eq!(
		conn.query_row("SELECT title FROM conversations WHERE id = ?1", [id], |row| {
			row.get::<_, String>(0)
		})?,
		"kept"
	);
	assert_eq!(
		conn.query_row("SELECT artifact_id FROM conversations WHERE id = ?1", [id], |row| {
			row.get::<_, Option<String>>(0)
		})?,
		None
	);
	assert_eq!(
		conn.query_row("SELECT group_id FROM conversations WHERE id = ?1", [id], |row| {
			row.get::<_, Option<String>>(0)
		})?,
		None
	);
	let artifact_tables: i64 = conn.query_row(
		"SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('artifacts', 'artifact_links')",
		[],
		|r| r.get(0),
	)?;
	assert_eq!(artifact_tables, 2);
	Ok(())
}

#[test]
fn invite_token_migration_keeps_legacy_whitelist_rows_unusable() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;

	// A store at the pre-invite-token version (9), with one legacy email row.
	for (index, sql) in super::MIGRATIONS.iter().take(9).enumerate() {
		conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", index + 1))?;
	}
	conn.execute("INSERT INTO whitelist (email) VALUES (?1)", ["legacy@example.com"])?;

	super::migrate(&conn)?;

	// The new column is nullable and leaves the legacy row in place.
	let token_hash: Option<String> = conn.query_row(
		"SELECT token_hash FROM whitelist WHERE email = ?1",
		["legacy@example.com"],
		|row| row.get(0),
	)?;
	assert_eq!(token_hash, None);
	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	Ok(())
}

/// Seeds one artifact row (id, user_id, title, kind).
fn seed_artifact(db: &Database, id: &str, user_id: &str, kind: &str) -> Result<()> {
	db.execute(
		ARTIFACTS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user_id.to_string()),
			DbValue::Text("Landing page".to_string()),
			DbValue::Text(kind.to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;
	Ok(())
}

#[test]
fn conversation_round_trips_its_artifact_id() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-conversation-artifact").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();

	let artifact_id = ArtifactId::new();
	seed_artifact(&db, &artifact_id.to_string(), "11111111-1111-1111-1111-111111111111", "design")?;

	let conversation_id = "aaaaaaaa-0000-0000-0000-000000000001";
	db.execute(
		CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
			DbValue::Text("with artifact".to_string()),
			DbValue::Text("openrouter".to_string()),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Text(artifact_id.to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;

	let conversation: Option<Conversation> =
		db.get_record(CONVERSATIONS_FIND_BY_ID, vec![DbValue::Text(conversation_id.to_string())])?;
	assert_eq!(conversation.expect("a conversation row").artifact_id, Some(artifact_id));
	Ok(())
}

#[test]
fn artifact_round_trips_and_rejects_unknown_kinds() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-artifacts").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();

	let valid_id = "aaaaaaaa-0000-0000-0000-000000000001";
	seed_artifact(&db, valid_id, "11111111-1111-1111-1111-111111111111", "design")?;
	let artifact: Option<Artifact> =
		db.get_record(ARTIFACTS_FIND_BY_ID, vec![DbValue::Text(valid_id.to_string())])?;
	let artifact = artifact.expect("an artifact row");
	assert_eq!(artifact.kind, ArtifactKind::Design);
	assert_eq!(artifact.title.to_string(), "Landing page");

	// A kind the type layer rejects does not decode.
	let invalid_id = "aaaaaaaa-0000-0000-0000-000000000002";
	seed_artifact(&db, invalid_id, "11111111-1111-1111-1111-111111111111", "writing")?;
	let invalid: Result<Option<Artifact>> =
		db.get_record(ARTIFACTS_FIND_BY_ID, vec![DbValue::Text(invalid_id.to_string())]);
	assert!(invalid.is_err());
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
			DbValue::Null,
			DbValue::Null,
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
