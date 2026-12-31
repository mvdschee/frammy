use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::chat::compaction::MIN_RETURNS,
		models::{
			artifact::artifacts::{Artifact, ArtifactId, ArtifactKind},
			auth::{Email, UserId},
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
		CONVERSATIONS_LIST_COMPACTION_CANDIDATES, CONVERSATIONS_MARK_COMPACTION_CHECKED,
		MESSAGES_INSERT, USERS_COUNT, USERS_DELETE, USERS_INSERT_FIRST_ADMIN,
		WHITELIST_INVITE_UPSERT, WHITELIST_LIST,
	},
	utils::{TestDir, seed_user},
};
use rusqlite::{Row, params_from_iter};
use std::{os::unix::fs::PermissionsExt, path::Path};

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
fn store_files_are_owner_only_and_sidecars_are_tightened() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-perms").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let mode = |path: &str| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;

	{
		let _db = Database::open(&db_path, &key_path).unwrap();
		assert_eq!(mode(db_path.as_str()), 0o600);
		assert_eq!(mode(key_path.as_str()), 0o600);
	}

	// existing SQLite sidecars are tightened when the store opens
	for suffix in ["-wal", "-shm", "-journal"] {
		let sidecar = format!("{}{suffix}", db_path.as_str());
		std::fs::write(&sidecar, b"").unwrap();
		std::fs::set_permissions(&sidecar, std::fs::Permissions::from_mode(0o644)).unwrap();
	}
	let (parent, name) = crate::core::handlers::filesystem::open_parent_of(&db_path)?;
	super::secure_store_files(&parent, &name, &db_path)?;
	for suffix in ["-wal", "-shm", "-journal"] {
		assert_eq!(mode(&format!("{}{suffix}", db_path.as_str())), 0o600);
	}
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
			vec![
				DbValue::Text("a@b.co".to_string()),
				DbValue::Text("hash".to_string()),
				DbValue::Text("2099-01-01T00:00:00+00:00".to_string()),
			],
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
			DbValue::Integer(0),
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
				DbValue::Text("2099-01-01T00:00:00+00:00".to_string()),
			]),
		)?;
		let second = conn.execute(
			WHITELIST_INVITE_UPSERT,
			params_from_iter(vec![
				DbValue::Text("a@b.co".to_string()),
				DbValue::Text("hash-two".to_string()),
				DbValue::Text("2099-01-01T00:00:00+00:00".to_string()),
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
		vec![
			DbValue::Text("keep@b.co".to_string()),
			DbValue::Text("hash".to_string()),
			DbValue::Text("2099-01-01T00:00:00+00:00".to_string()),
		],
	)?;

	let result: Result<()> = db.with_immediate_transaction(|conn| {
		conn.execute(
			WHITELIST_INVITE_UPSERT,
			params_from_iter(vec![
				DbValue::Text("a@b.co".to_string()),
				DbValue::Text("hash".to_string()),
				DbValue::Text("2099-01-01T00:00:00+00:00".to_string()),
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
	assert_eq!(tables, 24);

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
		"INSERT INTO users (id, email, name, password_hash, role, created_at) VALUES (?1, ?2, NULL, ?3, ?4, ?5)",
		rusqlite::params![
			"11111111-1111-1111-1111-111111111111",
			"legacy@example.com",
			"hash",
			"user",
			"2026-05-30T00:00:00+00:00",
		],
	)?;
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

	// The new columns are nullable and leave the legacy row in place; its
	// token hash stays NULL so it cannot register even with a fresh expiry.
	let (token_hash, expires_at): (Option<String>, Option<String>) = conn.query_row(
		"SELECT token_hash, expires_at FROM whitelist WHERE email = ?1",
		["legacy@example.com"],
		|row| Ok((row.get(0)?, row.get(1)?)),
	)?;
	assert_eq!(token_hash, None);
	assert!(expires_at.is_some());
	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	Ok(())
}

/// Seeds one artifact row (id, user_id, title, kind).
fn seed_artifact(db: &Database, id: &str, user_id: &str, kind: &str) -> Result<()> {
	let user = UserId::parse(user_id).map_err(|e| Error::Auth(e.to_string()))?;
	seed_user(db, user);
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
			DbValue::Integer(0),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;

	let conversation: Option<Conversation> = db.get_record(
		CONVERSATIONS_FIND_BY_ID,
		vec![
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
		],
	)?;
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
	let artifact: Option<Artifact> = db.get_record(
		ARTIFACTS_FIND_BY_ID,
		vec![
			DbValue::Text(valid_id.to_string()),
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
		],
	)?;
	let artifact = artifact.expect("an artifact row");
	assert_eq!(artifact.kind, ArtifactKind::Design);
	assert_eq!(artifact.title.to_string(), "Landing page");

	// A kind the type layer rejects does not decode.
	let invalid_id = "aaaaaaaa-0000-0000-0000-000000000002";
	seed_artifact(&db, invalid_id, "11111111-1111-1111-1111-111111111111", "writing")?;
	let invalid: Result<Option<Artifact>> = db.get_record(
		ARTIFACTS_FIND_BY_ID,
		vec![
			DbValue::Text(invalid_id.to_string()),
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
		],
	);
	assert!(invalid.is_err());
	Ok(())
}

/// Seeds one conversation row (id, updated_at; everything else filler) and
/// returns its id.
fn seed_conversation(db: &Database, id: &str, created_at: &str, updated_at: &str) -> Result<()> {
	let user = UserId::parse("11111111-1111-1111-1111-111111111111")
		.map_err(|e| Error::Auth(e.to_string()))?;
	seed_user(db, user);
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
			DbValue::Integer(0),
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
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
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

	// A compaction older than the last update leaves the chat a candidate
	// (new messages arrived after it); one at or after the last update means
	// the state is already summarized, so the next tick must not re-select it.
	let insert_compaction = |id: &str, created_at: &str| -> Result<()> {
		db.execute(
			COMPACTIONS_INSERT,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text("aaaaaaaa-0000-0000-0000-000000000001".to_string()),
				DbValue::Text("GOAL: x".to_string()),
				DbValue::Text("[]".to_string()),
				DbValue::Integer(100),
				DbValue::Integer(40),
				DbValue::Text("openai/gpt-4o-mini".to_string()),
				DbValue::Null,
				DbValue::Text(created_at.to_string()),
				DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
			],
		)?;
		Ok(())
	};
	insert_compaction("aaaaaaaa-2000-0000-0000-000000000001", "2026-05-29T00:00:00+00:00")?;
	let candidates: Vec<Conversation> = query()?;
	assert_eq!(candidates.len(), 1);

	insert_compaction("aaaaaaaa-2000-0000-0000-000000000002", "2026-05-30T00:00:00+00:00")?;
	assert!(query()?.is_empty());

	// A stale chat the scheduler already evaluated in its current state
	// (under the soft cap, say) is skipped; new activity moves updated_at
	// past the checked mark and makes it a candidate again.
	seed_conversation(
		&db,
		"aaaaaaaa-0000-0000-0000-000000000004",
		"2026-05-29T00:00:00+00:00",
		"2026-05-29T00:00:00+00:00",
	)?;
	seed_message(
		&db,
		"aaaaaaaa-1000-0000-0000-000000000006",
		"aaaaaaaa-0000-0000-0000-000000000004",
		"assistant",
		"2026-05-29T00:00:00+00:00",
	)?;
	db.execute(
		bump,
		vec![
			DbValue::Integer(2),
			DbValue::Text("aaaaaaaa-0000-0000-0000-000000000004".to_string()),
		],
	)?;
	let candidates: Vec<Conversation> = query()?;
	assert_eq!(candidates.len(), 1);
	db.execute(
		CONVERSATIONS_MARK_COMPACTION_CHECKED,
		vec![
			DbValue::Text("aaaaaaaa-0000-0000-0000-000000000004".to_string()),
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
			DbValue::Text("2026-05-29T00:00:00+00:00".to_string()),
		],
	)?;
	assert!(query()?.is_empty());

	db.execute(
		"UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
		vec![
			DbValue::Text("2026-05-31T00:00:00+00:00".to_string()),
			DbValue::Text("aaaaaaaa-0000-0000-0000-000000000004".to_string()),
		],
	)?;
	let candidates: Vec<Conversation> = query()?;
	assert_eq!(candidates.len(), 1);
	Ok(())
}

#[test]
fn compaction_rows_round_trip_and_latest_wins() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-compaction-rows").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let conversation_id = "aaaaaaaa-0000-0000-0000-000000000001";
	seed_conversation(
		&db,
		conversation_id,
		"2026-05-30T00:00:00+00:00",
		"2026-05-30T00:00:00+00:00",
	)?;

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
				DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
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
		vec![
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
		],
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
	let none: Option<Compaction> = db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![
			DbValue::Text("b".to_string()),
			DbValue::Text("11111111-1111-1111-1111-111111111111".to_string()),
		],
	)?;
	assert!(none.is_none());
	Ok(())
}

#[test]
fn foreign_keys_are_enabled_and_cascade_on_user_delete() -> Result<()> {
	let dir = TestDir::named("frammy-db-test-fk-enabled").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();

	let user = UserId::new();
	let artifact_id = ArtifactId::new();
	// Missing parent: refused by PRAGMA foreign_keys=ON.
	assert!(
		db.execute(
			ARTIFACTS_INSERT,
			vec![
				DbValue::Text(artifact_id.to_string()),
				DbValue::Text(user.to_string()),
				DbValue::Text("Title".to_string()),
				DbValue::Text("design".to_string()),
				DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
				DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			],
		)
		.is_err()
	);

	seed_user(&db, user);
	seed_artifact(&db, &artifact_id.to_string(), &user.to_string(), "design")?;
	db.execute(
		"INSERT INTO user_sessions (id, user_id, session_version, expires_at, created_at) VALUES ('s1', ?1, 0, '2099-01-01T00:00:00+00:00', '2026-05-30T00:00:00+00:00')",
		vec![DbValue::Text(user.to_string())],
	)?;
	db.execute(
		"INSERT INTO refresh_tokens (id, user_id, token_hash, expires_at, created_at, session_version, session_id) VALUES ('r1', ?1, 'hash', '2099-01-01T00:00:00+00:00', '2026-05-30T00:00:00+00:00', 0, 's1')",
		vec![DbValue::Text(user.to_string())],
	)?;
	db.execute(USERS_DELETE, vec![DbValue::Text(user.to_string())])?;
	assert_eq!(
		db.count(
			"SELECT count(*) FROM artifacts WHERE id = ?1",
			&[DbValue::Text(artifact_id.to_string())],
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE user_id = ?1",
			&[DbValue::Text(user.to_string())]
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM refresh_tokens WHERE user_id = ?1",
			&[DbValue::Text(user.to_string())]
		)?,
		0
	);
	Ok(())
}

#[test]
fn legacy_orphan_rows_abort_the_foreign_key_migration() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;
	for (index, sql) in
		super::MIGRATIONS.iter().take(super::FOREIGN_KEY_MIGRATION_VERSION as usize - 1).enumerate()
	{
		conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", index + 1))?;
	}
	conn.execute(
		"INSERT INTO conversations (id, user_id, title, provider, model, effort, created_at, updated_at) VALUES ('c1', 'missing-user', 'x', 'openrouter', 'm', NULL, '2026-05-30T00:00:00+00:00', '2026-05-30T00:00:00+00:00')",
		[],
	)?;

	let result = super::migrate(&conn);
	assert!(matches!(
		result,
		Err(Error::Database(ref message)) if message.contains("conversations.user_id")
	));
	// The migration was not applied and the data is untouched.
	assert_eq!(user_version(&conn)?, super::FOREIGN_KEY_MIGRATION_VERSION - 1,);
	assert_eq!(
		conn.query_row("SELECT count(*) FROM conversations WHERE id = 'c1'", [], |row| {
			row.get::<_, i64>(0)
		})?,
		1
	);
	Ok(())
}

#[test]
fn valid_legacy_data_survives_the_foreign_key_rebuild() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;
	for (index, sql) in
		super::MIGRATIONS.iter().take(super::FOREIGN_KEY_MIGRATION_VERSION as usize - 1).enumerate()
	{
		conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", index + 1))?;
	}
	conn.execute_batch(
		"INSERT INTO users (id, email, name, password_hash, role, created_at)
			VALUES ('u1', 'u1@example.com', NULL, 'hash', 'user', '2026-01-01T00:00:00+00:00');
		 INSERT INTO chat_groups (id, user_id, name, created_at, updated_at)
			VALUES ('g1', 'u1', 'Group', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
		 INSERT INTO projects (id, user_id, title, description, instruction, created_at, updated_at)
			VALUES ('p1', 'u1', 'Project', '', '', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
		 INSERT INTO artifacts (id, user_id, title, kind, created_at, updated_at, deleted_at)
			VALUES ('a1', 'u1', 'Artifact', 'design', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00', NULL);
		 INSERT INTO conversations (id, user_id, title, provider, model, effort, returns, deleted_at, artifact_id, group_id, project_id, created_at, updated_at)
			VALUES ('c1', 'u1', 'Chat', 'openrouter', 'm', NULL, 2, NULL, 'a1', 'g1', 'p1', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
		 INSERT INTO messages (id, conversation_id, role, content, reasoning, tool_call_id, tool_calls_json, created_at, prompt_tokens, completion_tokens, cached_tokens, cost_usd)
			VALUES ('m1', 'c1', 'user', 'hello', '', NULL, NULL, '2026-01-01T00:00:00+00:00', NULL, NULL, NULL, NULL);
		 INSERT INTO conversation_compactions (id, conversation_id, summary, key_moments, tokens_before, tokens_after, model, covered_through, created_at)
			VALUES ('k1', 'c1', 'GOAL: x', '[]', 10, 5, 'm', 'm1', '2026-01-01T00:00:00+00:00');
		 INSERT INTO message_attachments (message_id, id, user_id, conversation_id, size, created_at, media_type, file_name)
			VALUES ('m1', 'att1', 'u1', 'c1', 5, '2026-01-01T00:00:00+00:00', 'text/plain', 'f.txt');",
	)?;

	super::migrate(&conn)?;

	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	let (returns, artifact_id, group_id, project_id): (
		i64,
		Option<String>,
		Option<String>,
		Option<String>,
	) = conn.query_row(
		"SELECT returns, artifact_id, group_id, project_id FROM conversations WHERE id = 'c1'",
		[],
		|row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
	)?;
	assert_eq!(returns, 2);
	assert_eq!(artifact_id.as_deref(), Some("a1"));
	assert_eq!(group_id.as_deref(), Some("g1"));
	assert_eq!(project_id.as_deref(), Some("p1"));
	assert_eq!(
		conn.query_row(
			"SELECT count(*) FROM conversation_compactions WHERE conversation_id = 'c1'",
			[],
			|row| { row.get::<_, i64>(0) }
		)?,
		1
	);
	assert_eq!(
		conn.query_row(
			"SELECT count(*) FROM message_attachments WHERE conversation_id = 'c1'",
			[],
			|row| { row.get::<_, i64>(0) }
		)?,
		1
	);
	let foreign_keys: i64 = conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
	assert_eq!(foreign_keys, 1);
	assert!(super::check_foreign_keys(&conn).is_ok());

	// Cascades work on the rebuilt tables: deleting the group clears the
	// conversation's reference; deleting the conversation removes its
	// messages, compactions and attachments.
	conn.execute("DELETE FROM chat_groups WHERE id = 'g1'", [])?;
	let group_id: Option<String> =
		conn.query_row("SELECT group_id FROM conversations WHERE id = 'c1'", [], |row| row.get(0))?;
	assert_eq!(group_id, None);
	conn.execute("DELETE FROM conversations WHERE id = 'c1'", [])?;
	assert_eq!(
		conn.query_row("SELECT count(*) FROM messages WHERE conversation_id = 'c1'", [], |row| {
			row.get::<_, i64>(0)
		})?,
		0
	);
	assert_eq!(
		conn.query_row(
			"SELECT count(*) FROM conversation_compactions WHERE conversation_id = 'c1'",
			[],
			|row| row.get::<_, i64>(0),
		)?,
		0
	);
	assert_eq!(
		conn.query_row(
			"SELECT count(*) FROM message_attachments WHERE conversation_id = 'c1'",
			[],
			|row| row.get::<_, i64>(0),
		)?,
		0
	);
	Ok(())
}

#[test]
fn foreign_key_check_reports_inconsistent_rows() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;
	super::migrate(&conn)?;
	conn.pragma_update(None, "foreign_keys", false)?;
	conn.execute(
		"INSERT INTO artifacts (id, user_id, title, kind, created_at, updated_at) VALUES ('a1', 'missing', 'x', 'design', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
		[],
	)?;
	assert!(super::check_foreign_keys(&conn).is_err());
	Ok(())
}

#[test]
fn session_allowlist_migration_preserves_existing_store_data() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;
	// A store at the version before session support (0010).
	for (index, sql) in super::MIGRATIONS.iter().take(10).enumerate() {
		conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", index + 1))?;
	}
	assert_eq!(user_version(&conn)?, 10);
	conn.execute_batch(
		"INSERT INTO users (id, email, name, password_hash, role, created_at)
			VALUES ('u1', 'u1@example.com', NULL, 'hash', 'user', '2026-01-01T00:00:00+00:00');
		 INSERT INTO provider_keys (user_id, provider, api_key, updated_at)
			VALUES ('u1', 'openrouter', 'existing-provider-key-material', '2026-01-01T00:00:00+00:00');
		 INSERT INTO refresh_tokens (id, user_id, token_hash, expires_at, created_at)
			VALUES ('r1', 'u1', 'hash', '2099-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');",
	)?;

	super::migrate(&conn)?;

	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	let provider_key: String = conn.query_row(
		"SELECT api_key FROM provider_keys WHERE user_id = 'u1' AND provider = 'openrouter'",
		[],
		|row| row.get(0),
	)?;
	assert_eq!(provider_key, "existing-provider-key-material");
	let session_version: i64 =
		conn.query_row("SELECT session_version FROM users WHERE id = 'u1'", [], |row| row.get(0))?;
	assert_eq!(session_version, 0);

	let sessions: i64 = conn.query_row(
		"SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'user_sessions'",
		[],
		|row| row.get(0),
	)?;
	assert_eq!(sessions, 1);
	let revoked: i64 = conn.query_row(
		"SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'revoked_access_tokens'",
		[],
		|row| row.get(0),
	)?;
	assert_eq!(revoked, 0);
	// The legacy refresh row survives and fails closed with NULL session links.
	let (legacy_version, legacy_session): (Option<i64>, Option<String>) = conn.query_row(
		"SELECT session_version, session_id FROM refresh_tokens WHERE id = 'r1'",
		[],
		|row| Ok((row.get(0)?, row.get(1)?)),
	)?;
	assert_eq!(legacy_version, None);
	assert_eq!(legacy_session, None);
	let foreign_keys: i64 = conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
	assert_eq!(foreign_keys, 1);
	assert!(super::check_foreign_keys(&conn).is_ok());
	Ok(())
}

#[test]
fn purge_job_migration_backfills_existing_deleted_targets() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;
	for (index, sql) in super::MIGRATIONS.iter().take(13).enumerate() {
		conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", index + 1))?;
	}
	conn.execute_batch(
		"INSERT INTO users (id, email, name, password_hash, role, created_at)
			VALUES ('u1', 'u1@example.com', NULL, 'hash', 'user', '2026-01-01T00:00:00+00:00');
		 INSERT INTO conversations (id, user_id, title, provider, model, effort, created_at, updated_at, deleted_at)
			VALUES ('c-deleted', 'u1', '', 'openrouter', 'm', NULL, '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00', '2026-01-02T00:00:00+00:00');
		 INSERT INTO conversations (id, user_id, title, provider, model, effort, created_at, updated_at)
			VALUES ('c-live', 'u1', '', 'openrouter', 'm', NULL, '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
		 INSERT INTO artifacts (id, user_id, title, kind, created_at, updated_at, deleted_at)
			VALUES ('a-deleted', 'u1', 'Design', 'design', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00', '2026-01-03T00:00:00+00:00');",
	)?;

	super::migrate(&conn)?;

	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	let conversation_job: (String, String, String) = conn.query_row(
		"SELECT target_id, state, created_at FROM purge_jobs WHERE kind = 'conversation'",
		[],
		|row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
	)?;
	assert_eq!(conversation_job.0, "c-deleted");
	assert_eq!(conversation_job.1, "pending");
	assert_eq!(conversation_job.2, "2026-01-02T00:00:00+00:00");
	let artifact_job: (String, String, String) = conn.query_row(
		"SELECT target_id, state, created_at FROM purge_jobs WHERE kind = 'artifact'",
		[],
		|row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
	)?;
	assert_eq!(artifact_job.0, "a-deleted");
	assert_eq!(artifact_job.1, "pending");
	assert_eq!(artifact_job.2, "2026-01-03T00:00:00+00:00");
	let jobs: i64 = conn.query_row("SELECT count(*) FROM purge_jobs", [], |row| row.get(0))?;
	assert_eq!(jobs, 2);
	let empty_generation: i64 =
		conn.query_row("SELECT count(*) FROM purge_jobs WHERE generation = ''", [], |row| {
			row.get(0)
		})?;
	assert_eq!(empty_generation, 0);
	Ok(())
}

#[test]
fn verification_detail_scrub_migration_clears_legacy_details() -> Result<()> {
	let conn = rusqlite::Connection::open_in_memory()?;
	// A store at the version before the detail scrub (0012).
	for (index, sql) in super::MIGRATIONS.iter().take(12).enumerate() {
		conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", index + 1))?;
	}
	conn.execute_batch(
		"INSERT INTO users (id, email, name, password_hash, role, created_at)
			VALUES ('u1', 'u1@example.com', NULL, 'hash', 'user', '2026-01-01T00:00:00+00:00');
		 INSERT INTO model_verifications (user_id, provider, model, status, detail, verified_at)
			VALUES ('u1', 'openrouter', 'm', 'error', 'raw provider secret body', '2026-01-01T00:00:00+00:00');",
	)?;

	super::migrate(&conn)?;

	assert_eq!(user_version(&conn)?, super::MIGRATIONS.len() as u32);
	let (status, detail): (String, Option<String>) = conn.query_row(
		"SELECT status, detail FROM model_verifications WHERE user_id = 'u1' AND provider = 'openrouter' AND model = 'm'",
		[],
		|row| Ok((row.get(0)?, row.get(1)?)),
	)?;
	assert_eq!(status, "error");
	assert_eq!(detail, None);
	Ok(())
}
