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

// FILESYSTEM
pub const FILE_PERMISSION: u32 = 0o600;
pub const DIR_PERMISSION: u32 = 0o700;
const DATA_DIR_ENV: &str = "DATA_DIR";
const DATA_DIR_DEFAULT: &str = ".data/";
const STORE_FILE: &str = "store.json";

// LOGGING
const RUST_LOG: &str = "RUST_LOG";
const RUST_LOG_DEFAULT: &str = "frammy=debug,tower_http=debug";

impl Config {
	pub fn init() -> Result<Self> {
		let rust_log = load_env(RUST_LOG).unwrap_or_else(|_| RUST_LOG_DEFAULT.to_string());
		let data_dir = load_env(DATA_DIR_ENV).unwrap_or_else(|_| DATA_DIR_DEFAULT.to_string());

		let safe_data_dir = safe_path("./", data_dir.as_str())?;
		let safe_store_path = safe_path(safe_data_dir.as_str(), STORE_FILE)?;

		Ok(Config {
			log_level: LogLevel::from(rust_log),
			data_dir: safe_data_dir,
			store_path: safe_store_path,
		})
	}
}

fn load_env(key: &str) -> Result<String> {
	match env::var(key) {
		Ok(val) => Ok(val),
		Err(_err) => Err(Error::Env(key.to_string())),
	}
}
