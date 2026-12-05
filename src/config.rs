use crate::{
	Error, Result,
	core::{
		handlers::filesystem::safe_path,
		models::config::{Config, DataDir, LogLevel},
	},
};
use std::{env, fs};

pub const JWT_SECRET_MIN_LEN: usize = 32;
pub const PASSWORD_MIN_LEN: usize = 8;
/// 256 bits, SQLCipher's AES-256 key size; stored hex-encoded, one char pair per byte
pub const KEY_BYTES: usize = 32;

// FILESYSTEM
pub const FILE_PERMISSION: u32 = 0o600;
pub const DIR_PERMISSION: u32 = 0o700;
const DATA_DIR_ENV: &str = "DATA_DIR";
const DATA_DIR_DEFAULT: &str = ".data/";

// STORE (encrypted SQLite, repository/)
pub const STORE_DB_FILE: &str = "store.db";
pub const STORE_KEY_FILE: &str = "store.key";

// LOGGING
const RUST_LOG: &str = "RUST_LOG";
const RUST_LOG_DEFAULT: &str = "frammy=debug,tower_http=debug";

impl Config {
	pub fn init() -> Result<Self> {
		let rust_log = load_env(RUST_LOG).unwrap_or_else(|_| RUST_LOG_DEFAULT.to_string());
		let data_dir = load_env(DATA_DIR_ENV).unwrap_or_else(|_| DATA_DIR_DEFAULT.to_string());

		let safe_data_dir = safe_path("./", data_dir.as_str())?;
		let safe_db_path = safe_path(safe_data_dir.as_str(), STORE_DB_FILE)?;
		let safe_keyfile_path = safe_path(safe_data_dir.as_str(), STORE_KEY_FILE)?;

		Ok(Config {
			log_level: LogLevel::from(rust_log),
			data_dir: safe_data_dir,
			db_path: safe_db_path,
			keyfile_path: safe_keyfile_path,
		})
	}
}

fn load_env(key: &str) -> Result<String> {
	match env::var(key) {
		Ok(val) => Ok(val),
		Err(_err) => Err(Error::Env(key.to_string())),
	}
}
