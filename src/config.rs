use crate::{
	Error, Result,
	core::{
		handlers::filesystem::validate_relative,
		models::{
			auth::JwtSecret,
			config::{
				AllowedOrigins, AssetsDir, Config, DataDir, Host, LocalModelsUrl, LogLevel,
				MAX_UPLOAD_BYTES, MAX_UPLOAD_BYTES_MIN, Port, StoreDbPath, StoreKeyPath,
				TrustProxy, USER_STORAGE_MAX_BYTES, USER_STORAGE_MAX_BYTES_MIN,
			},
		},
	},
};
use std::env;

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
/// the JWT signing secret's keyfile, next to the store keyfile; `JWT_SECRET`
/// env overrides it
pub const JWT_KEY_FILE: &str = "jwt.key";

// HTTP SERVER (spec 02-api)
const HOST_ENV: &str = "HOST";
const HOST_DEFAULT: &str = "127.0.0.1";
const PORT_ENV: &str = "PORT";
const PORT_DEFAULT: &str = "8080";
/// optional: overrides the `jwt.key` keyfile (one process per data directory;
/// do not share a secret across replicas)
const JWT_SECRET_ENV: &str = "JWT_SECRET";
/// CORS origins allowed to call the API, comma-separated; default is the dev SPA.
/// Full origins only (scheme/host/effective port); mixed http/https and
/// non-loopback http origins are rejected at startup.
const ALLOWED_ORIGINS_ENV: &str = "ALLOWED_ORIGINS";
const ALLOWED_ORIGINS_DEFAULT: &str = "http://localhost:5173";
/// optional: which client-IP header to trust from a reverse proxy: `off`
/// (default, use the socket peer), `cf` (`CF-Connecting-IP`), or
/// `x-forwarded-for` (rightmost `X-Forwarded-For` entry). Only set when a
/// proxy fronts Frammy.
const TRUST_PROXY_ENV: &str = "TRUST_PROXY";
const TRUST_PROXY_DEFAULT: &str = "off";

// STATIC ASSETS (services/web, SPA fallback; relative to the working directory)
/// optional: directory with the built SPA (`frontend/dist`); when missing the
/// server stays API-only
const ASSETS_DIR_ENV: &str = "ASSETS_DIR";
const ASSETS_DIR_DEFAULT: &str = "./frontend/dist";

// LOCAL PROVIDER (services/providers/local.rs)
/// optional: OpenAI-compatible endpoint of the operator's own server (LM
/// Studio, Ollama, ...); unset disables the `local` provider
const LOCAL_MODELS_URL_ENV: &str = "LOCAL_MODELS_URL";

// STORAGE LIMITS (boot-time quotas; see models::config::StorageLimits)
/// optional: largest single file an upload, share, or serving route accepts
/// (bytes); must be at least 1 MiB. Default keeps the historical 25 MiB.
const MAX_UPLOAD_BYTES_ENV: &str = "MAX_UPLOAD_BYTES";
/// optional: most bytes one account's data directory may hold; must be at
/// least 1 GiB. Default keeps the historical 5 GiB.
const USER_STORAGE_MAX_BYTES_ENV: &str = "USER_STORAGE_MAX_BYTES";

// LOGGING
const RUST_LOG: &str = "RUST_LOG";
// Default to info: handler-level debug events would otherwise leak user
// conversation and tool output into the log stream.
const RUST_LOG_DEFAULT: &str = "frammy=info,tower_http=info";

impl Config {
	pub fn init() -> Result<Self> {
		let rust_log = load_env(RUST_LOG).unwrap_or_else(|_| RUST_LOG_DEFAULT.to_string());
		let raw_data_dir = load_env(DATA_DIR_ENV).unwrap_or_else(|_| DATA_DIR_DEFAULT.to_string());

		let data_dir = DataDir::try_new(&raw_data_dir)?;
		let db_path = StoreDbPath::try_new(&data_dir, &validate_relative(STORE_DB_FILE)?)?;
		let keyfile_path = StoreKeyPath::try_new(&data_dir, &validate_relative(STORE_KEY_FILE)?)?;

		let host = Host::try_new(
			load_env(HOST_ENV).unwrap_or_else(|_| HOST_DEFAULT.to_string()).as_str(),
		)?;
		let port = load_env(PORT_ENV)
			.unwrap_or_else(|_| PORT_DEFAULT.to_string())
			.parse::<u16>()
			.map_err(|e| Error::Config(format!("invalid {PORT_ENV}: {e}")))?;
		let jwt_secret_override = match load_env(JWT_SECRET_ENV) {
			Ok(secret) => Some(JwtSecret::try_new(secret)?),
			Err(_) => None,
		};
		let allowed_origins = AllowedOrigins::try_new(
			&load_env(ALLOWED_ORIGINS_ENV).unwrap_or_else(|_| ALLOWED_ORIGINS_DEFAULT.to_string()),
		)
		.map_err(|e| Error::Config(format!("invalid {ALLOWED_ORIGINS_ENV}: {e}")))?;
		let trust_proxy_mode =
			load_env(TRUST_PROXY_ENV).unwrap_or_else(|_| TRUST_PROXY_DEFAULT.to_string());
		let trust_proxy = TrustProxy::try_new(&trust_proxy_mode)
			.map_err(|e| Error::Config(format!("invalid {TRUST_PROXY_ENV}: {e}")))?;
		let raw_assets_dir =
			load_env(ASSETS_DIR_ENV).unwrap_or_else(|_| ASSETS_DIR_DEFAULT.to_string());
		let safe_assets_dir = AssetsDir::try_new(&raw_assets_dir)?;
		let local_models_url = match load_env(LOCAL_MODELS_URL_ENV) {
			Ok(url) => Some(LocalModelsUrl::try_new(&url)?),
			Err(_) => None,
		};
		let raw_max_upload_bytes = load_env(MAX_UPLOAD_BYTES_ENV)
			.unwrap_or_else(|_| MAX_UPLOAD_BYTES.to_string())
			.parse::<usize>()
			.map_err(|e| Error::Config(format!("invalid {MAX_UPLOAD_BYTES_ENV}: {e}")))?;
		if raw_max_upload_bytes < MAX_UPLOAD_BYTES_MIN {
			return Err(Error::Config(format!(
				"{MAX_UPLOAD_BYTES_ENV} must be at least {MAX_UPLOAD_BYTES_MIN} bytes"
			)));
		}
		let raw_user_storage_max_bytes = load_env(USER_STORAGE_MAX_BYTES_ENV)
			.unwrap_or_else(|_| USER_STORAGE_MAX_BYTES.to_string())
			.parse::<u64>()
			.map_err(|e| Error::Config(format!("invalid {USER_STORAGE_MAX_BYTES_ENV}: {e}")))?;
		if raw_user_storage_max_bytes < USER_STORAGE_MAX_BYTES_MIN {
			return Err(Error::Config(format!(
				"{USER_STORAGE_MAX_BYTES_ENV} must be at least {USER_STORAGE_MAX_BYTES_MIN} bytes"
			)));
		}

		Ok(Config {
			log_level: LogLevel::from(rust_log),
			data_dir,
			db_path,
			keyfile_path,
			host,
			port: Port::try_new(port)?,
			jwt_secret_override,
			allowed_origins,
			trust_proxy,
			assets_dir: safe_assets_dir,
			local_models_url,
			max_upload_bytes: raw_max_upload_bytes,
			user_storage_max_bytes: raw_user_storage_max_bytes,
		})
	}
}

fn load_env(key: &str) -> Result<String> {
	match env::var(key) {
		Ok(val) => Ok(val),
		Err(_err) => Err(Error::Env(key.to_string())),
	}
}
