use crate::{
	core::models::{auth::JwtSecret, filesystem::SafePath},
	newtype,
};
use std::convert::AsRef;

// no Debug: the struct holds JwtSecret, which must never format into a log line
#[derive(Clone)]
pub struct Config {
	pub log_level: LogLevel,
	pub data_dir: DataDir,
	pub db_path: StoreDbPath,
	pub keyfile_path: StoreKeyPath,
	// --- HTTP server (spec 02-api) ---
	pub host: Host,
	pub port: Port,
	/// HS256 signing secret for auth JWTs, validated at startup (min 32 bytes).
	pub jwt_secret: JwtSecret,
	/// CORS origins allowed to call the API; comma-separated `ALLOWED_ORIGINS`.
	pub allowed_origins: AllowedOrigins,
	/// Directory with the built SPA (`ASSETS_DIR`); when it doesn't exist on
	/// disk the server stays API-only.
	pub assets_dir: AssetsDir,
}

impl Port {
	pub fn try_new(port: u16) -> crate::Result<Self> {
		if port == 0 {
			return Err(crate::Error::Config("port must not be 0".to_string()));
		}
		Ok(Self(port))
	}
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

newtype!(
	/// Root data directory (validated in `config.rs` via `safe_path`).
	DataDir(SafePath)
);

newtype!(
	/// The encrypted SQLite store file inside the data dir.
	StoreDbPath(SafePath)
);

newtype!(
	/// The keyfile that opens the store, inside the data dir.
	StoreKeyPath(SafePath)
);

/// Unwraps back to the `SafePath` for filesystem handlers.
impl AsRef<SafePath> for DataDir {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl From<SafePath> for DataDir {
	fn from(path: SafePath) -> Self {
		DataDir(path)
	}
}

impl AsRef<SafePath> for StoreDbPath {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl From<SafePath> for StoreDbPath {
	fn from(path: SafePath) -> Self {
		StoreDbPath(path)
	}
}

impl AsRef<SafePath> for StoreKeyPath {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl From<SafePath> for StoreKeyPath {
	fn from(path: SafePath) -> Self {
		StoreKeyPath(path)
	}
}

newtype!(
	/// Directory with the built SPA (validated via `safe_path`).
	AssetsDir(SafePath)
);

impl AsRef<SafePath> for AssetsDir {
	fn as_ref(&self) -> &SafePath {
		&self.0
	}
}

impl From<SafePath> for AssetsDir {
	fn from(path: SafePath) -> Self {
		AssetsDir(path)
	}
}

newtype!(
	/// Bind address of the HTTP server, default `127.0.0.1`
	Host(String)
);

impl Host {
	pub fn try_new(s: &str) -> crate::Result<Self> {
		// must be parseable as an IP or a resolvable hostname; light check here,
		// the real proof is TcpListener::bind failing at startup
		if s.trim().is_empty() {
			return Err(crate::Error::Config("host must not be empty".to_string()));
		}
		Ok(Self(s.trim().to_string()))
	}
}

newtype!(
	/// TCP port the HTTP server listens on, default `8080`
	Port(u16)
);

/// CORS origins allowed to call the API (`ALLOWED_ORIGINS`, comma-separated).
#[derive(Debug, Clone)]
pub struct AllowedOrigins(pub Vec<String>);

impl std::str::FromStr for AllowedOrigins {
	type Err = crate::Error;

	fn from_str(s: &str) -> crate::Result<Self> {
		let origins: Vec<String> =
			s.split(',').map(str::trim).filter(|o| !o.is_empty()).map(String::from).collect();
		if origins.is_empty() {
			return Err(crate::Error::Config(
				"ALLOWED_ORIGINS must list at least one origin".to_string(),
			));
		}
		Ok(Self(origins))
	}
}
