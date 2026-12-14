//! Cipher: the SQLCipher encryption key management.

// SQLCipher: the store DB is encrypted at rest with a keyfile in the data dir
// (docs/sqlite-store.md). The keyfile is generated once at first run and never
// regenerated; losing it means losing the data.
use crate::{
	Error, Result,
	config::{FILE_PERMISSION, JWT_KEY_FILE, KEY_BYTES},
	core::models::filesystem::SafePath,
};
use rusqlite::Connection;
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt};

/// The keyfile, read back or generated on first run. Returns the 64 lowercase
/// hex characters SQLCipher opens with. The raw key never leaves the
/// repository; no Debug or logging of it anywhere.
pub fn ensure_keyfile(path: &SafePath) -> Result<String> {
	if let Some(key) = read_keyfile(path)? {
		return Ok(key);
	}

	let key = generate_key()?;
	tracing::info!("no keyfile found; generated a new one at {}", path);
	// 0600 (FILE_PERMISSION): the keyfile is the only thing that opens the store
	let mut file = fs::OpenOptions::new()
		.write(true)
		.create_new(true)
		.mode(FILE_PERMISSION)
		.open(path.as_str())
		.map_err(|e| Error::Database(format!("Failed to create keyfile {}: {}", path, e)))?;
	file.write_all(key.as_bytes())
		.map_err(|e| Error::Database(format!("Failed to write keyfile {}: {}", path, e)))?;

	Ok(key)
}

/// The JWT signing secret, read back or generated on first run, from
/// `jwt.key` next to the store keyfile. Same rules as the store keyfile:
/// 64 hex characters, 0600, never regenerated. `JWT_SECRET` (see config.rs)
/// overrides the file, so multiple instances can share one secret.
pub fn ensure_jwt_keyfile(data_dir: &SafePath) -> Result<String> {
	let path = crate::core::handlers::filesystem::safe_path(data_dir.as_str(), JWT_KEY_FILE)?;

	if let Some(key) = read_hex_key(&path, "jwt keyfile")? {
		return Ok(key);
	}

	let key = generate_key()?;
	tracing::info!("no jwt keyfile found; generated a new one at {}", path);
	// 0600 (FILE_PERMISSION): the keyfile signs every access token
	let mut file = fs::OpenOptions::new()
		.write(true)
		.create_new(true)
		.mode(FILE_PERMISSION)
		.open(path.as_str())
		.map_err(|e| Error::Config(format!("Failed to create jwt keyfile {}: {}", path, e)))?;
	file.write_all(key.as_bytes())
		.map_err(|e| Error::Config(format!("Failed to write jwt keyfile {}: {}", path, e)))?;

	Ok(key)
}

/// Must run before anything else on the connection. A wrong key only shows on
/// the first read, so this reads straight away and says so plainly.
pub fn unlock(conn: &Connection, key: &str) -> Result<()> {
	// the raw-key form: 64 hex characters, so no password stretching on every open.
	// The key is checked hex by the keyfile round-trip, so it can't break out of the quotes.
	conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", key))?;
	conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
		.map_err(|_| Error::Database("The database key doesn't open this file".to_string()))
}

fn read_keyfile(path: &SafePath) -> Result<Option<String>> {
	read_hex_key(path, "Keyfile")
}

/// Shared read-back for both keyfiles: hex, lowercase, `KEY_BYTES` long.
/// `label` appears in error messages ("Keyfile", "jwt keyfile").
fn read_hex_key(path: &SafePath, label: &str) -> Result<Option<String>> {
	let content = match fs::read(path.as_str()) {
		Ok(content) => content,
		Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
		Err(e) => return Err(e.into()),
	};

	let key = String::from_utf8(content)
		.map_err(|_| Error::Database(format!("{label} {} is not valid UTF-8", path)))?
		.trim()
		.to_string();

	if !is_valid_key(&key) {
		return Err(Error::Database(format!(
			"{label} {} is not {} hex characters",
			path,
			KEY_BYTES * 2
		)));
	}

	Ok(Some(key))
}

fn generate_key() -> Result<String> {
	let mut bytes = [0u8; KEY_BYTES];
	getrandom::fill(&mut bytes)
		.map_err(|e| Error::Database(format!("Generate database key: {e}")))?;

	Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn is_valid_key(key: &str) -> bool {
	key.len() == KEY_BYTES * 2
		&& key.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}
