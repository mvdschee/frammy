//! Cipher: the SQLCipher encryption key management.

// SQLCipher: the store DB is encrypted at rest with a keyfile in the data dir
// (docs/sqlite-store.md). The keyfile is generated once at first run and never
// regenerated; losing it means losing the data.
use crate::{
	Error, Result,
	config::{JWT_KEY_FILE, KEY_BYTES},
	core::{
		handlers::filesystem::{self, ConfinedDir},
		models::filesystem::{RelativePath, SafePath},
	},
};
use rusqlite::Connection;

/// Most bytes a keyfile may hold: 64 hex characters plus a trailing newline,
/// bounded so a huge or hostile file cannot be loaded into memory.
const KEYFILE_MAX_BYTES: u64 = 128;

/// The keyfile, read back or generated on first run. Returns the 64 lowercase
/// hex characters SQLCipher opens with. The raw key never leaves the
/// repository; no Debug or logging of it anywhere.
pub fn ensure_keyfile(path: &SafePath) -> Result<String> {
	let (parent, name) = filesystem::open_parent_of(path).map_err(|e| {
		Error::Database(format!("Failed to open keyfile directory for {path}: {e}"))
	})?;
	if let Some(key) = read_hex_key_in(&parent, &name, "Keyfile", path)? {
		return Ok(key);
	}

	let key = generate_key()?;
	tracing::info!("no keyfile found; generated a new one at {}", path);
	// 0600 (FILE_PERMISSION): the keyfile is the only thing that opens the store
	filesystem::create_new_bootstrap_file(&parent, &name, key.as_bytes())
		.map_err(|e| Error::Database(format!("Failed to create keyfile {path}: {e}")))?;

	Ok(key)
}

/// The JWT signing secret, read back or generated on first run, from
/// `jwt.key` next to the store keyfile. Same rules as the store keyfile:
/// 64 hex characters, 0600, never regenerated. `JWT_SECRET` (see config.rs)
/// overrides the file, so multiple instances can share one secret.
pub fn ensure_jwt_keyfile(data_dir: &SafePath) -> Result<String> {
	let parent = ConfinedDir::open_trusted(data_dir)
		.map_err(|e| Error::Config(format!("Failed to open data dir for jwt keyfile: {e}")))?;
	let name = RelativePath::try_new(JWT_KEY_FILE)?;
	let path = filesystem::safe_path(data_dir.as_str(), JWT_KEY_FILE)?;

	if let Some(key) = read_hex_key_in(&parent, &name, "jwt keyfile", &path)? {
		return Ok(key);
	}

	let key = generate_key()?;
	tracing::info!("no jwt keyfile found; generated a new one at {}", path);
	// 0600 (FILE_PERMISSION): the keyfile signs every access token
	filesystem::create_new_bootstrap_file(&parent, &name, key.as_bytes())
		.map_err(|e| Error::Config(format!("Failed to create jwt keyfile {path}: {e}")))?;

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

/// Shared read-back for both keyfiles: bounded no-follow read, hex,
/// lowercase, `KEY_BYTES` long. `label` appears in error messages
/// ("Keyfile", "jwt keyfile").
fn read_hex_key_in(
	parent: &ConfinedDir,
	name: &RelativePath,
	label: &str,
	path: &SafePath,
) -> Result<Option<String>> {
	if !parent.exists(name)? {
		return Ok(None);
	}
	filesystem::secure_bootstrap_file(parent, name)
		.map_err(|e| Error::Database(format!("Failed to secure {label} {path}: {e}")))?;
	let content = parent
		.read_bounded(name, KEYFILE_MAX_BYTES)
		.map_err(|e| Error::Database(format!("Failed to read {label} {path}: {e}")))?;

	let key = String::from_utf8(content)
		.map_err(|_| Error::Database(format!("{label} {path} is not valid UTF-8")))?
		.trim()
		.to_string();

	if !is_valid_key(&key) {
		return Err(Error::Database(format!(
			"{label} {path} is not {} hex characters",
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

#[cfg(test)]
#[path = "cipher.test.rs"]
mod tests;
