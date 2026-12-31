//! Database: the SQLCipher-encrypted SQLite store.

// Generic executor over one SQLCipher-encrypted SQLite file (docs/sqlite-store.md).
// Shape follows finance's repository: all SQL lives in migrations/ and schemas.rs,
// callers decode rows through `TryFrom<&Row>` impls in core/models.
use super::cipher;
use crate::{
	Error, Result,
	core::{
		handlers::filesystem::{self, ConfinedDir},
		models::filesystem::{RelativePath, SafePath},
	},
};
use rusqlite::{Connection, Row, ToSql, TransactionBehavior, params_from_iter, types::Assign};
use std::sync::Mutex;

/// applied in order; the count applied is stored in `PRAGMA user_version`
const MIGRATIONS: &[&str] = &[
	include_str!("../../migrations/0001_create_auth.sql"),
	include_str!("../../migrations/0002_create_chat.sql"),
	include_str!("../../migrations/0003_create_providers.sql"),
	include_str!("../../migrations/0004_create_settings.sql"),
	include_str!("../../migrations/0005_create_usage.sql"),
	include_str!("../../migrations/0006_create_memory.sql"),
	include_str!("../../migrations/0007_create_artifacts.sql"),
	include_str!("../../migrations/0008_create_groups_projects.sql"),
	include_str!("../../migrations/0009_add_attachment_files.sql"),
	include_str!("../../migrations/0010_add_whitelist_token_hash.sql"),
	include_str!("../../migrations/0011_add_sessions.sql"),
	include_str!("../../migrations/0012_enforce_foreign_keys.sql"),
	include_str!("../../migrations/0013_scrub_verification_details.sql"),
	include_str!("../../migrations/0014_create_purge_jobs.sql"),
	include_str!("../../migrations/0015_harden_auth_tokens.sql"),
	include_str!("../../migrations/0016_add_compaction_checked.sql"),
	include_str!("../../migrations/0017_add_whitelist_expires_at.sql"),
	include_str!("../../migrations/0018_create_task_runs.sql"),
	include_str!("../../migrations/0019_add_conversation_private.sql"),
	include_str!("../../migrations/0020_one_artifact_link.sql"),
];

/// 1-based version of the migration that introduces the foreign keys. The
/// orphan preflight runs immediately before it is applied.
const FOREIGN_KEY_MIGRATION_VERSION: u32 = 12;

/// Parent rows every foreign-keyed child must resolve to. Checked on legacy
/// data before the foreign-key migration rebuilds the tables: unexplained
/// orphans abort the migration instead of being silently deleted.
const FOREIGN_KEY_PREFLIGHT_CHECKS: &[(&str, &str)] = &[
	(
		"conversations.user_id",
		"SELECT count(*) FROM conversations t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"conversations.artifact_id",
		"SELECT count(*) FROM conversations t WHERE t.artifact_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM artifacts p WHERE p.id = t.artifact_id)",
	),
	(
		"conversations.group_id",
		"SELECT count(*) FROM conversations t WHERE t.group_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM chat_groups p WHERE p.id = t.group_id)",
	),
	(
		"conversations.project_id",
		"SELECT count(*) FROM conversations t WHERE t.project_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM projects p WHERE p.id = t.project_id)",
	),
	(
		"conversation_compactions.conversation_id",
		"SELECT count(*) FROM conversation_compactions t WHERE NOT EXISTS (SELECT 1 FROM conversations p WHERE p.id = t.conversation_id)",
	),
	(
		"chat_groups.user_id",
		"SELECT count(*) FROM chat_groups t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"projects.user_id",
		"SELECT count(*) FROM projects t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"artifacts.user_id",
		"SELECT count(*) FROM artifacts t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"artifact_links.from_id",
		"SELECT count(*) FROM artifact_links t WHERE NOT EXISTS (SELECT 1 FROM artifacts p WHERE p.id = t.from_id)",
	),
	(
		"artifact_links.to_id",
		"SELECT count(*) FROM artifact_links t WHERE NOT EXISTS (SELECT 1 FROM artifacts p WHERE p.id = t.to_id)",
	),
	(
		"message_attachments.user_id",
		"SELECT count(*) FROM message_attachments t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"message_attachments.message_id",
		"SELECT count(*) FROM message_attachments t WHERE NOT EXISTS (SELECT 1 FROM messages p WHERE p.id = t.message_id)",
	),
	(
		"message_attachments.conversation_id",
		"SELECT count(*) FROM message_attachments t WHERE NOT EXISTS (SELECT 1 FROM conversations p WHERE p.id = t.conversation_id)",
	),
	(
		"messages.conversation_id",
		"SELECT count(*) FROM messages t WHERE NOT EXISTS (SELECT 1 FROM conversations p WHERE p.id = t.conversation_id)",
	),
	(
		"provider_keys.user_id",
		"SELECT count(*) FROM provider_keys t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"model_verifications.user_id",
		"SELECT count(*) FROM model_verifications t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"user_kv.user_id",
		"SELECT count(*) FROM user_kv t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"usage_events.user_id",
		"SELECT count(*) FROM usage_events t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"memory_progress.conversation_id",
		"SELECT count(*) FROM memory_progress t WHERE NOT EXISTS (SELECT 1 FROM conversations p WHERE p.id = t.conversation_id)",
	),
	(
		"memory_progress.user_id",
		"SELECT count(*) FROM memory_progress t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"memory_runs.user_id",
		"SELECT count(*) FROM memory_runs t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"memory_compactions.user_id",
		"SELECT count(*) FROM memory_compactions t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
	(
		"refresh_tokens.user_id",
		"SELECT count(*) FROM refresh_tokens t WHERE NOT EXISTS (SELECT 1 FROM users p WHERE p.id = t.user_id)",
	),
];

pub enum DbValue {
	Text(String),
	Integer(i64),
	Real(f64),
	Null,
}

impl DbValue {
	/// `Some` → Text, `None` → NULL (not the empty string, which breaks
	/// JSON columns on read-back).
	pub fn from_option_text(value: Option<String>) -> Self {
		match value {
			Some(text) => DbValue::Text(text),
			None => DbValue::Null,
		}
	}

	pub fn from_option_integer(value: Option<i64>) -> Self {
		match value {
			Some(number) => DbValue::Integer(number),
			None => DbValue::Null,
		}
	}

	pub fn from_option_real(value: Option<f64>) -> Self {
		match value {
			Some(number) => DbValue::Real(number),
			None => DbValue::Null,
		}
	}
}

impl ToSql for DbValue {
	fn to_sql(&self, a: Assign) -> rusqlite::Result<()> {
		match self {
			DbValue::Text(s) => a.assign_transient_text(s.clone()),
			DbValue::Integer(i) => a.assign_int(*i),
			DbValue::Real(f) => a.assign_real(*f),
			DbValue::Null => a.assign_null(),
		}
	}
}

/// One encrypted SQLite file, one store. The connection is single-threaded
/// (rusqlite is `!Sync`), hence the mutex; this workload has short, rare writes.
pub struct Database {
	conn: Mutex<Connection>,
}

impl Database {
	/// Opens (or creates) the encrypted store at `db_path`, reading back or
	/// creating the keyfile at `keyfile_path` (config-built SafePaths), and
	/// applies pending migrations.
	pub fn open(db_path: &SafePath, keyfile_path: &SafePath) -> Result<Self> {
		let (parent, db_name) = filesystem::open_parent_of(db_path).map_err(|e| {
			Error::Database(format!("Failed to open store directory for {db_path}: {e}"))
		})?;
		let exists = parent
			.exists(&db_name)
			.map_err(|e| Error::Database(format!("Failed to inspect {db_path}: {e}")))?;
		if exists {
			// tighten an existing store to owner-only before reading or writing
			filesystem::secure_bootstrap_file(&parent, &db_name)
				.map_err(|e| Error::Database(format!("Failed to secure {db_path}: {e}")))?;
		} else {
			// pre-create with 0600 so SQLCipher opens an owner-only file and
			// derives the same mode for its journals
			filesystem::create_new_bootstrap_file(&parent, &db_name, &[])
				.map_err(|e| Error::Database(format!("Failed to create {db_path}: {e}")))?;
		}

		let key = cipher::ensure_keyfile(keyfile_path)?;

		// Residual: SQLCipher opens the database by path through its C API, so
		// this one open is not descriptor-relative. The private `0700` data
		// directory, owner-only file mode, and nonroot runtime mitigate it.
		let conn = Connection::open(db_path.as_str())
			.map_err(|e| Error::Database(format!("Failed to open {}: {}", db_path, e)))?;
		cipher::unlock(&conn, &key)?;
		if !exists {
			tracing::info!("no store found; created a new one at {}", db_path);
		}
		migrate(&conn)?;
		secure_store_files(&parent, &db_name, db_path)?;

		Ok(Self {
			conn: Mutex::new(conn),
		})
	}

	pub fn execute(&self, sql: &str, params: Vec<DbValue>) -> Result<usize> {
		let conn = self.conn.lock().map_err(|_| Error::LockPoisoned)?;
		Ok(conn.execute(sql, params_from_iter(params))?)
	}

	pub fn get_record<T>(&self, sql: &str, params: Vec<DbValue>) -> Result<Option<T>>
	where
		T: for<'r, 's> TryFrom<&'r Row<'s>, Error = Error>,
	{
		let conn = self.conn.lock().map_err(|_| Error::LockPoisoned)?;
		let mut stmt = conn.prepare(sql)?;
		let mut rows = stmt.query(params_from_iter(params))?;

		match rows.next()? {
			Some(row) => Ok(Some(T::try_from(row)?)),
			None => Ok(None),
		}
	}

	/// First column of the first row as an integer (count queries).
	pub fn count(&self, sql: &str, params: &[DbValue]) -> Result<i64> {
		let conn = self.conn.lock().map_err(|_| Error::LockPoisoned)?;
		Ok(conn.query_row(sql, params_from_iter(params.iter()), |row| row.get(0))?)
	}

	pub fn get_records<T>(&self, sql: &str, params: Vec<DbValue>) -> Result<Vec<T>>
	where
		T: for<'r, 's> TryFrom<&'r Row<'s>, Error = Error>,
	{
		let conn = self.conn.lock().map_err(|_| Error::LockPoisoned)?;
		let mut stmt = conn.prepare(sql)?;
		let mut rows = stmt.query(params_from_iter(params))?;

		let mut records = Vec::new();
		while let Some(row) = rows.next()? {
			records.push(T::try_from(row)?);
		}
		Ok(records)
	}

	/// Runs `f` inside one immediate transaction while holding the connection
	/// mutex for the whole transaction: `Ok` commits, `Err` (early `?`
	/// included) rolls back. Only the `conn` argument may touch the store
	/// inside `f`; calling back into `Database` would re-lock the mutex and
	/// deadlock. Callers check affected-row counts from `conn.execute` and
	/// return an error to roll back. Never hold the transaction across a
	/// provider call or filesystem work.
	pub fn with_immediate_transaction<T>(
		&self,
		f: impl FnOnce(&Connection) -> Result<T>,
	) -> Result<T> {
		let mut conn = self.conn.lock().map_err(|_| Error::LockPoisoned)?;
		let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
		let value = f(&tx)?;
		tx.commit()?;
		Ok(value)
	}
}

#[cfg(test)]
#[path = "db.test.rs"]
mod tests;

fn migrate(conn: &Connection) -> Result<()> {
	// Rebuild migrations drop and recreate tables; enforcement must be off
	// while that happens so no FK cascade deletes copied rows.
	conn.pragma_update(None, "foreign_keys", false)?;
	let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;

	for (index, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
		let target = (index + 1) as u32;
		if target == FOREIGN_KEY_MIGRATION_VERSION {
			preflight_foreign_keys(conn)?;
		}
		// migration and version bump in one transaction, so a failure leaves nothing half-applied
		conn.execute_batch(&format!("BEGIN; {} PRAGMA user_version = {}; COMMIT;", sql, target))
			.map_err(|e| Error::Database(format!("Migration {} failed: {}", target, e)))?;
	}

	check_foreign_keys(conn)?;
	conn.pragma_update(None, "foreign_keys", true)?;

	Ok(())
}

/// Keeps the store and any SQLite journal sidecars owner-only (`0600`).
fn secure_store_files(
	parent: &ConfinedDir,
	db_name: &RelativePath,
	db_path: &SafePath,
) -> Result<()> {
	let name = db_name.as_str();
	for suffix in ["", "-wal", "-shm", "-journal"] {
		let candidate = RelativePath::try_new(&format!("{name}{suffix}"))?;
		let exists = parent
			.exists(&candidate)
			.map_err(|e| Error::Database(format!("Failed to inspect {db_path}{suffix}: {e}")))?;
		if exists {
			filesystem::secure_bootstrap_file(parent, &candidate)
				.map_err(|e| Error::Database(format!("Failed to secure {db_path}{suffix}: {e}")))?;
		}
	}
	Ok(())
}

/// Aborts before the foreign-key migration if legacy data holds orphan rows,
/// naming the violated relationship and count without touching the data.
fn preflight_foreign_keys(conn: &Connection) -> Result<()> {
	for (label, sql) in FOREIGN_KEY_PREFLIGHT_CHECKS {
		let orphans: i64 = conn.query_row(sql, [], |row| row.get(0))?;
		if orphans > 0 {
			return Err(Error::Database(format!(
				"foreign key preflight failed: {label} has {orphans} orphan row(s)"
			)));
		}
	}
	Ok(())
}

/// Verifies the whole store against its foreign keys; any violation aborts
/// startup rather than leaving the app running on inconsistent rows.
fn check_foreign_keys(conn: &Connection) -> Result<()> {
	let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
	let mut rows = stmt.query([])?;
	if let Some(row) = rows.next()? {
		let table: String = row.get(0)?;
		let rowid: i64 = row.get::<_, Option<i64>>(1)?.unwrap_or(-1);
		let parent: String = row.get(2)?;
		return Err(Error::Database(format!(
			"foreign key check failed: {table} row {rowid} references missing {parent}"
		)));
	}
	Ok(())
}
