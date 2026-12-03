use crate::{
	Error, Result,
	core::{
		handlers::filesystem::safe_path,
		models::config::{Config, LogLevel, WorkspaceDir},
	},
};
use std::{env, fs};

// FILESYSTEM
pub const FILE_PERMISSION: u32 = 0o600;
pub const DIR_PERMISSION: u32 = 0o700;
const WORKSPACE_DIR_ENV: &str = "WORKSPACE_DIR";
const WORKSPACE_DIR_DEFAULT: &str = ".workspace/";

// LOGGING
const RUST_LOG: &str = "RUST_LOG";
const RUST_LOG_DEFAULT: &str = "frammy=debug,tower_http=debug";

impl Config {
	pub fn init() -> Result<Self> {
		let rust_log = load_env(RUST_LOG).unwrap_or_else(|_| RUST_LOG_DEFAULT.to_string());
		let workspace_dir =
			load_env(WORKSPACE_DIR_ENV).unwrap_or_else(|_| WORKSPACE_DIR_DEFAULT.to_string());

		let safe_workspace_dir = safe_path("./", workspace_dir.as_str())?;

		Ok(Config {
			log_level: LogLevel::from(rust_log),
			workspace_dir: safe_workspace_dir,
		})
	}
}

fn load_env(key: &str) -> Result<String> {
	match env::var(key) {
		Ok(val) => Ok(val),
		Err(_err) => Err(Error::Env(key.to_string())),
	}
}
