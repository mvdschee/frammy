//! Config: the domain types for the application configuration.

use crate::{
	core::models::{
		auth::JwtSecret,
		filesystem::{ConfigPath, RelativePath, SafePath},
	},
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
	/// HS256 signing secret override from `JWT_SECRET`; `None` falls back to
	/// the `jwt.key` keyfile in the data dir (loaded during setup).
	pub jwt_secret_override: Option<JwtSecret>,
	/// CORS origins allowed to call the API; comma-separated `ALLOWED_ORIGINS`.
	pub allowed_origins: AllowedOrigins,
	/// Whether a trusted reverse proxy sits in front of the server
	/// (`TRUST_PROXY`); only then do its headers name the client.
	pub trust_proxy: TrustProxy,
	/// Directory with the built SPA (`ASSETS_DIR`); when it doesn't exist on
	/// disk the server stays API-only.
	pub assets_dir: AssetsDir,
	/// OpenAI-compatible endpoint of the `local` provider (`LOCAL_MODELS_URL`);
	/// `None` until the operator sets it.
	pub local_models_url: Option<LocalModelsUrl>,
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

impl AsRef<str> for LogLevel {
	fn as_ref(&self) -> &str {
		&self.0
	}
}

newtype!(
	/// Root data directory (`DATA_DIR`), resolved by `ConfigPath::try_new`.
	DataDir(ConfigPath)
);

newtype!(
	/// The encrypted SQLite store file inside the data dir.
	StoreDbPath(ConfigPath)
);

impl StoreDbPath {
	/// Builds the store file path directly inside the data dir.
	pub fn try_new(data_dir: &DataDir, relative: &RelativePath) -> crate::Result<Self> {
		Ok(StoreDbPath(store_file_in(data_dir, relative)?))
	}
}

newtype!(
	/// The keyfile that opens the store, inside the data dir.
	StoreKeyPath(ConfigPath)
);

impl StoreKeyPath {
	/// Builds the store keyfile path directly inside the data dir.
	pub fn try_new(data_dir: &DataDir, relative: &RelativePath) -> crate::Result<Self> {
		Ok(StoreKeyPath(store_file_in(data_dir, relative)?))
	}
}

/// Joins a single-file relative name onto the data dir for the derived store
/// paths; nested paths are rejected so the store file is a direct child.
fn store_file_in(data_dir: &DataDir, relative: &RelativePath) -> crate::Result<ConfigPath> {
	let name = relative.as_str();
	if name.is_empty() || name.contains('/') {
		return Err(crate::Error::Config(
			"store path must be a single file name in the data dir".to_string(),
		));
	}
	data_dir.join_relative(relative)
}

impl DataDir {
	pub fn try_new(raw: &str) -> crate::Result<Self> {
		Ok(DataDir(ConfigPath::try_new(raw)?))
	}
}

impl AsRef<SafePath> for DataDir {
	fn as_ref(&self) -> &SafePath {
		self.0.as_ref()
	}
}

impl AsRef<SafePath> for StoreDbPath {
	fn as_ref(&self) -> &SafePath {
		self.0.as_ref()
	}
}

impl AsRef<SafePath> for StoreKeyPath {
	fn as_ref(&self) -> &SafePath {
		self.0.as_ref()
	}
}

newtype!(
	/// Directory with the built SPA (`ASSETS_DIR`), resolved by
	/// `ConfigPath::try_new`.
	AssetsDir(ConfigPath)
);

impl AssetsDir {
	pub fn try_new(raw: &str) -> crate::Result<Self> {
		Ok(AssetsDir(ConfigPath::try_new(raw)?))
	}
}

impl AsRef<SafePath> for AssetsDir {
	fn as_ref(&self) -> &SafePath {
		self.0.as_ref()
	}
}

newtype!(
	/// Bind address of the HTTP server, default `127.0.0.1`
	Host(String)
);

impl Host {
	pub fn try_new(s: &str) -> crate::Result<Self> {
		// only checked for presence here; the real proof is
		// TcpListener::bind failing at startup
		if s.trim().is_empty() {
			return Err(crate::Error::Config("host must not be empty".to_string()));
		}
		Ok(Self(s.trim().to_string()))
	}
}

newtype!(
	/// OpenAI-compatible endpoint of the operator's own server (LM Studio,
	/// Ollama, ...), `LOCAL_MODELS_URL`; the only base URL that comes from
	/// config. Optional: set only when the `local` provider is used.
	LocalModelsUrl(String)
);

impl LocalModelsUrl {
	pub fn try_new(s: &str) -> crate::Result<Self> {
		let trimmed = s.trim();
		if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
			return Err(crate::Error::Config(format!(
				"LOCAL_MODELS_URL must start with http:// or https://, got `{trimmed}`"
			)));
		}
		Ok(Self(trimmed.trim_end_matches('/').to_string()))
	}
}

newtype!(
	/// TCP port the HTTP server listens on, default `8080`
	Port(u16)
);

newtype!(
	/// Whether the server runs behind a trusted reverse proxy that reports
	/// the client in `CF-Connecting-IP` / `X-Forwarded-For` (see
	/// `middleware.rs::trusted_client_ip`; client-supplied leftmost entries
	/// are ignored, so fake header rotation cannot bypass the rate limiter).
	/// Off by default: a directly exposed server must use the socket address
	/// or rate limits and audit logs can be spoofed.
	TrustProxy(bool)
);

impl TrustProxy {
	pub fn try_new(s: &str) -> crate::Result<Self> {
		match s.trim().to_ascii_lowercase().as_str() {
			"true" => Ok(Self(true)),
			"false" => Ok(Self(false)),
			_ => Err(crate::Error::Config("must be `true` or `false`".to_string())),
		}
	}
}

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

#[cfg(test)]
#[path = "config.test.rs"]
mod tests;
