use crate::{core::models::filesystem::SafePath, newtype};
use std::convert::AsRef;

#[derive(Debug, Clone)]
pub struct Config {
	pub log_level: LogLevel,
	pub workspace_dir: WorkspaceDir,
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

pub type WorkspaceDir = SafePath;

// newtype!(
//    /// Which loging should be collected / displayed
//    /// default: frammy=debug,tower_http=debug
//    WorkspaceDir(String)
// );
//
// impl From<String> for WorkspaceDir {
// 	fn from(s: String) -> Self {
// 		WorkspaceDir(s)
// 	}
// }
