use crate::{
	core::models::{
		auth::JwtSecret,
		filesystem::{ConfigPath, RelativePath, SafePath},
	},
	newtype,
};
use std::{convert::AsRef, net::IpAddr};
use url::Url;

// --- Storage limits (boot-time quotas; spec: filesystem quotas) ---
/// Largest single file an upload, share, or serving route accepts. Optional
/// env var `MAX_UPLOAD_BYTES`; must be at least [`MAX_UPLOAD_BYTES_MIN`].
pub const MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_UPLOAD_BYTES_MIN: usize = 1024 * 1024;
/// Most bytes one account's data directory may hold across uploads,
/// workspaces, project folders, artifacts and memories. Optional env var
/// `USER_STORAGE_MAX_BYTES`; must be at least [`USER_STORAGE_MAX_BYTES_MIN`].
pub const USER_STORAGE_MAX_BYTES: u64 = 5 * 1024 * 1024 * 1024;
pub const USER_STORAGE_MAX_BYTES_MIN: u64 = 1024 * 1024 * 1024;
/// Most filesystem entries (files plus directories) one account's data
/// directory may hold. Bounds zero-byte file storms the byte cap cannot see.
pub const USER_STORAGE_MAX_ENTRIES: u64 = 50_000;
/// Multipart body overhead above one file's upload limit.
pub const UPLOAD_BODY_OVERHEAD_BYTES: usize = 5 * 1024 * 1024;

/// Boot-time storage limits, resolved from env config at startup and passed
/// down through the setup flow (server state, job contexts, tool contexts)
/// instead of process globals — so the data flow from config to enforcement
/// stays visible start to finish.
#[derive(Clone, Copy)]
pub struct StorageLimits {
	/// Largest single file an upload, share, or serving route accepts.
	pub max_upload_bytes: usize,
	/// Most bytes one account's data directory may hold.
	pub max_storage_bytes: u64,
	/// Most filesystem entries one account's data directory may hold.
	pub max_entries: u64,
}

impl StorageLimits {
	pub const fn new(max_upload_bytes: usize, max_storage_bytes: u64, max_entries: u64) -> Self {
		Self {
			max_upload_bytes,
			max_storage_bytes,
			max_entries,
		}
	}

	/// The compiled-in reference values: what the process runs with when no
	/// env vars are set, and what tests build tighter fixtures from.
	pub const fn defaults() -> Self {
		Self::new(MAX_UPLOAD_BYTES, USER_STORAGE_MAX_BYTES, USER_STORAGE_MAX_ENTRIES)
	}

	/// Largest multipart upload route body (one file plus overhead).
	pub const fn upload_body_limit(&self) -> usize {
		self.max_upload_bytes + UPLOAD_BODY_OVERHEAD_BYTES
	}
}

impl Config {
	/// The operator's storage limits for this boot.
	pub fn storage_limits(&self) -> StorageLimits {
		StorageLimits::new(
			self.max_upload_bytes,
			self.user_storage_max_bytes,
			USER_STORAGE_MAX_ENTRIES,
		)
	}
}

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
	/// CORS origins allowed to call the API, from `ALLOWED_ORIGINS`; validated
	/// as scheme/host/effective-port origins with one http or https policy.
	pub allowed_origins: AllowedOrigins,
	/// Which client-IP header to trust (`TRUST_PROXY`: `off`, `cf`, or
	/// `x-forwarded-for`); the selected proxy header names the visitor.
	pub trust_proxy: TrustProxy,
	/// Directory with the built SPA (`ASSETS_DIR`); when it doesn't exist on
	/// disk the server stays API-only.
	pub assets_dir: AssetsDir,
	/// OpenAI-compatible endpoint of the `local` provider (`LOCAL_MODELS_URL`);
	/// `None` until the operator sets it.
	pub local_models_url: Option<LocalModelsUrl>,
	// --- Storage limits (spec: filesystem quotas, boot-time) ---
	/// Largest single file an upload, share, or serving route accepts
	/// (`MAX_UPLOAD_BYTES`, default 25 MiB).
	pub max_upload_bytes: usize,
	/// Most bytes one account's data directory may hold
	/// (`USER_STORAGE_MAX_BYTES`, default 5 GiB).
	pub user_storage_max_bytes: u64,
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

/// Normalizes IPv4-mapped IPv6 addresses to their IPv4 form for consistent
/// client addresses and rate-limit keys.
pub(crate) fn normalize_ip(ip: IpAddr) -> IpAddr {
	match ip {
		IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
			Some(v4) => IpAddr::V4(v4),
			None => IpAddr::V6(v6),
		},
		IpAddr::V4(v4) => IpAddr::V4(v4),
	}
}

/// Which client-IP header to trust (`TRUST_PROXY`). Off by default: a
/// directly reachable server must use the socket address, or clients could
/// spoof their address by sending headers themselves. Setting `cf` or
/// `x-forwarded-for` is the admin explicitly saying a proxy fronts Frammy and
/// that header names the visitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustProxy {
	/// Ignore forwarding headers; always use the socket peer address.
	Off,
	/// Trust `CF-Connecting-IP`.
	Cf,
	/// Trust the rightmost `X-Forwarded-For` entry.
	XForwardedFor,
}

impl TrustProxy {
	pub fn try_new(mode: &str) -> crate::Result<Self> {
		match mode.trim().to_ascii_lowercase().as_str() {
			"off" => Ok(Self::Off),
			"cf" => Ok(Self::Cf),
			"x-forwarded-for" => Ok(Self::XForwardedFor),
			_ => Err(crate::Error::Config(
				"TRUST_PROXY must be `off`, `cf`, or `x-forwarded-for`".to_string(),
			)),
		}
	}
}

newtype!(
	/// A normalized web origin: lowercase scheme and host, effective port
	/// omitted when it is the scheme default (`http://example.com`,
	/// `https://example.com:8443`). Construction rejects paths, credentials,
	/// queries, fragments, wildcards, opaque `null`, and non-http(s) schemes.
	WebOrigin(String),
	derive(Eq, Hash)
);

impl WebOrigin {
	pub fn try_new(raw: &str) -> crate::Result<Self> {
		let trimmed = raw.trim();
		if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
			return Err(crate::Error::Config("origin must not be empty or null".to_string()));
		}
		let url = Url::parse(trimmed)
			.map_err(|_| crate::Error::Config("origin is not a valid URL".to_string()))?;
		let scheme = url.scheme();
		if scheme != "http" && scheme != "https" {
			return Err(crate::Error::Config("origin scheme must be http or https".to_string()));
		}
		if !url.username().is_empty() || url.password().is_some() {
			return Err(crate::Error::Config("origin must not contain credentials".to_string()));
		}
		if url.path() != "/" {
			return Err(crate::Error::Config("origin must not contain a path".to_string()));
		}
		if url.query().is_some() || url.fragment().is_some() {
			return Err(crate::Error::Config(
				"origin must not contain a query or fragment".to_string(),
			));
		}
		let host = url
			.host()
			.ok_or_else(|| crate::Error::Config("origin must contain a host".to_string()))?;
		let host = match host {
			url::Host::Domain(domain) => {
				let domain = domain.to_ascii_lowercase();
				if domain.is_empty() || domain == "null" || domain.contains('*') {
					return Err(crate::Error::Config("origin host is not allowed".to_string()));
				}
				domain
			},
			url::Host::Ipv4(v4) => v4.to_string(),
			url::Host::Ipv6(v6) => format!("[{}]", v6),
		};
		let port = url
			.port_or_known_default()
			.ok_or_else(|| crate::Error::Config("origin has no port".to_string()))?;
		if port == 0 {
			return Err(crate::Error::Config("origin port must not be 0".to_string()));
		}
		let default_port = if scheme == "https" {
			443
		} else {
			80
		};
		let canonical = if port == default_port {
			format!("{scheme}://{host}")
		} else {
			format!("{scheme}://{host}:{port}")
		};
		Ok(Self(canonical))
	}

	pub fn is_https(&self) -> bool {
		self.0.starts_with("https://")
	}

	pub fn is_loopback(&self) -> bool {
		let Ok(url) = Url::parse(&self.0) else {
			return false;
		};
		match url.host() {
			Some(url::Host::Domain(domain)) => {
				let domain = domain.to_ascii_lowercase();
				domain == "localhost" || domain.ends_with(".localhost")
			},
			Some(url::Host::Ipv4(v4)) => v4.is_loopback(),
			Some(url::Host::Ipv6(v6)) => v6.is_loopback(),
			None => false,
		}
	}
}

/// CORS origins allowed to call the API (`ALLOWED_ORIGINS`, comma-separated).
/// The list is normalized and validated as one deployment policy: origins
/// cannot mix http and https, and http origins are only allowed for loopback
/// development hosts. Non-loopback deployments must use https.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedOrigins {
	origins: Vec<WebOrigin>,
}

impl AllowedOrigins {
	pub fn try_new(raw: &str) -> crate::Result<Self> {
		let mut origins = Vec::new();
		for part in raw.split(',') {
			let part = part.trim();
			if part.is_empty() {
				return Err(crate::Error::Config(
					"ALLOWED_ORIGINS must list origins without empty entries".to_string(),
				));
			}
			let origin = WebOrigin::try_new(part)?;
			if !origins.contains(&origin) {
				origins.push(origin);
			}
		}
		if origins.is_empty() {
			return Err(crate::Error::Config(
				"ALLOWED_ORIGINS must list at least one origin".to_string(),
			));
		}
		let any_https = origins.iter().any(WebOrigin::is_https);
		let any_http = origins.iter().any(|origin| !origin.is_https());
		if any_https && any_http {
			return Err(crate::Error::Config(
				"ALLOWED_ORIGINS must not mix http and https origins".to_string(),
			));
		}
		if any_http && origins.iter().any(|origin| !origin.is_loopback()) {
			return Err(crate::Error::Config(
				"http origins are only allowed for loopback development hosts; use https for non-loopback deployments"
					.to_string(),
			));
		}
		Ok(Self {
			origins,
		})
	}

	pub fn origins(&self) -> &[WebOrigin] {
		&self.origins
	}

	pub fn is_https_only(&self) -> bool {
		self.origins.iter().all(WebOrigin::is_https)
	}

	pub fn allows(&self, origin: &WebOrigin) -> bool {
		self.origins.contains(origin)
	}

	/// True only for a syntactically valid origin that is on the allowlist.
	/// Malformed or opaque values (`null`) never match.
	pub fn allows_header(&self, raw: &str) -> bool {
		WebOrigin::try_new(raw).is_ok_and(|origin| self.origins.contains(&origin))
	}
}

impl std::str::FromStr for AllowedOrigins {
	type Err = crate::Error;

	fn from_str(s: &str) -> crate::Result<Self> {
		Self::try_new(s)
	}
}

#[cfg(test)]
#[path = "config.test.rs"]
mod tests;
