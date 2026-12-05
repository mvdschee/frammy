use crate::{core::models::filesystem::SafePath, newtype};
use std::convert::AsRef;

#[derive(Debug, Clone)]
pub struct Config {
	pub log_level: LogLevel,
	pub data_dir: DataDir,
	pub db_path: StoreDbPath,
	pub keyfile_path: StoreKeyPath,
}

newtype!(
   /// Which loging should be collected / displayed
   /// default: frammy=debug,tower_http=debug
   LogLevel(String)
);

impl From<String> for LogLevel {
	fn from(s: String) -> Self {
		LogLevel(s)
	}
}

impl std::borrow::Borrow<str> for LogLevel {
	fn borrow(&self) -> &str {
		&self.0
	}
}

impl AsRef<str> for LogLevel {
	fn as_ref(&self) -> &str {
		&self.0
	}
}

pub type DataDir = SafePath;
/// the encrypted SQLite store file inside the data dir
pub type StoreDbPath = SafePath;
/// the keyfile that opens the store, inside the data dir
pub type StoreKeyPath = SafePath;
