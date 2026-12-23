//! Database: the SQLCipher-encrypted SQLite store.

// Generic executor over one SQLCipher-encrypted SQLite file (docs/sqlite-store.md).
// Shape follows finance's repository: all SQL lives in migrations/ and schemas.rs,
// callers decode rows through `TryFrom<&Row>` impls in core/models.
use super::cipher;
use crate::{
	Error, Result,
	core::{handlers::filesystem::check_path_exists, models::filesystem::SafePath},
};
use rusqlite::{Connection, Row, ToSql, params_from_iter, types::Assign};
use std::sync::Mutex;

/// applied in order to a new store; `user_version` holds `LEGACY_COUNT` plus
/// the number applied, so squash-era versions (21+) never collide with the
/// pre-squash chain (1..=20)
const MIGRATIONS: &[&str] = &[
	include_str!("../../migrations/0001_create_auth.sql"),
	include_str!("../../migrations/0002_create_chat.sql"),
	include_str!("../../migrations/0003_create_providers.sql"),
	include_str!("../../migrations/0004_create_settings.sql"),
	include_str!("../../migrations/0005_create_usage.sql"),
	include_str!("../../migrations/0006_create_memory.sql"),
];

/// The pre-squash chain, kept only to upgrade stores created before the
/// baseline squash: their `user_version` (1..=20) indexes this list. Its final
/// state is exactly the squashed baseline schema, so finishing the chain lands
/// the store on `LEGACY_COUNT + MIGRATIONS.len()`.
const LEGACY_MIGRATIONS: &[&str] = &[
	include_str!("../../migrations/legacy/0001_create_auth.sql"),
	include_str!("../../migrations/legacy/0002_create_chat.sql"),
	include_str!("../../migrations/legacy/0003_create_provider_keys.sql"),
	include_str!("../../migrations/legacy/0004_create_provider_settings.sql"),
	include_str!("../../migrations/legacy/0005_add_conversation_effort.sql"),
	include_str!("../../migrations/legacy/0006_create_model_verifications.sql"),
	include_str!("../../migrations/legacy/0007_add_provider_compaction.sql"),
	include_str!("../../migrations/legacy/0008_instance_provider_config.sql"),
	include_str!("../../migrations/legacy/0009_create_user_kv.sql"),
	include_str!("../../migrations/legacy/0010_settings_one_blob.sql"),
	include_str!("../../migrations/legacy/0011_message_attachments.sql"),
	include_str!("../../migrations/legacy/0012_message_attachments_media_type.sql"),
	include_str!("../../migrations/legacy/0013_message_reasoning.sql"),
	include_str!("../../migrations/legacy/0014_usage_accounting.sql"),
	include_str!("../../migrations/legacy/0015_create_conversation_compactions.sql"),
	include_str!("../../migrations/legacy/0016_add_conversation_returns.sql"),
	include_str!("../../migrations/legacy/0017_add_compaction_covered_through.sql"),
	include_str!("../../migrations/legacy/0018_memory_extraction.sql"),
	include_str!("../../migrations/legacy/0019_memory_compactions.sql"),
	include_str!("../../migrations/legacy/0020_conversation_deleted_at.sql"),
];

const LEGACY_COUNT: u32 = LEGACY_MIGRATIONS.len() as u32;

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
		let key = cipher::ensure_keyfile(keyfile_path)?;

		let exists = check_path_exists(db_path);

		let conn = Connection::open(db_path.as_str())
			.map_err(|e| Error::Database(format!("Failed to open {}: {}", db_path, e)))?;
		cipher::unlock(&conn, &key)?;
		if !exists {
			tracing::info!("no store found; created a new one at {}", db_path);
		}
		migrate(&conn)?;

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
}

#[cfg(test)]
#[path = "db.test.rs"]
mod tests;

fn migrate(conn: &Connection) -> Result<()> {
	let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;

	if version == 0 {
		apply(conn, MIGRATIONS, 0, |index| LEGACY_COUNT + index as u32 + 1)?;
		return Ok(());
	}

	if version <= LEGACY_COUNT {
		// store created before the squash: finish the legacy chain, which ends
		// on the baseline schema, then move it onto the squash-era numbering
		apply(conn, LEGACY_MIGRATIONS, version as usize, |index| index as u32 + 1)?;
		let baseline = LEGACY_COUNT + MIGRATIONS.len() as u32;
		conn.execute_batch(&format!("PRAGMA user_version = {};", baseline))?;
		return Ok(());
	}

	let applied = (version - LEGACY_COUNT) as usize;
	apply(conn, MIGRATIONS, applied, |index| LEGACY_COUNT + index as u32 + 1)?;
	Ok(())
}

fn apply(
	conn: &Connection,
	migrations: &[&str],
	from: usize,
	version_for: impl Fn(usize) -> u32,
) -> Result<()> {
	for (index, sql) in migrations.iter().enumerate().skip(from) {
		let version = version_for(index);
		// migration and version bump in one transaction, so a failure leaves nothing half-applied
		conn.execute_batch(&format!("BEGIN; {} PRAGMA user_version = {}; COMMIT;", sql, version))
			.map_err(|e| Error::Database(format!("Migration {} failed: {}", version, e)))?;
	}

	Ok(())
}
