//! Database: the SQLCipher-encrypted SQLite store.

// Generic executor over one SQLCipher-encrypted SQLite file (docs/sqlite-store.md).
// Shape follows finance's repository: all SQL lives in migrations/ and schemas.rs,
// callers decode rows through `TryFrom<&Row>` impls in core/models.
use super::cipher;
use crate::{
	Error, Result,
	core::{handlers::filesystem::check_path_exists, models::filesystem::SafePath},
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
	let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;

	for (index, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
		// migration and version bump in one transaction, so a failure leaves nothing half-applied
		conn.execute_batch(&format!("BEGIN; {} PRAGMA user_version = {}; COMMIT;", sql, index + 1))
			.map_err(|e| Error::Database(format!("Migration {} failed: {}", index + 1, e)))?;
	}

	Ok(())
}
