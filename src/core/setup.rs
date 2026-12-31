use crate::{
	Result,
	config::DIR_PERMISSION,
	core::{
		handlers::{
			auth::{first_run, generate_setup_token},
			chat::stream_hub::StreamRegistry,
			filesystem::{self, ConfinedDir},
			tasks::{JobContext, spawn as spawn_tasks},
		},
		models::{
			auth::JwtSecret,
			config::{Config, DataDir, LogLevel, StoreDbPath, StoreKeyPath},
		},
	},
	repository::{cache::CacheRepository, cipher, db::Database},
	services::web::{
		self, HttpServer, HttpServerConfig, HttpServerState, handlers::auth::CookiePolicy,
		rate_limit::RateLimitStore,
	},
};
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

pub struct HandleLogging {
	log_level: LogLevel,
}

impl HandleLogging {
	pub fn new(log_level: LogLevel) -> Self {
		Self {
			log_level,
		}
	}

	pub fn init(&self) {
		tracing_subscriber::registry()
			.with(tracing_subscriber::EnvFilter::new(&self.log_level))
			.with(tracing_subscriber::fmt::layer())
			.init();
	}
}

pub struct HandleFileSystem {
	data_dir: DataDir,
}

impl HandleFileSystem {
	pub fn new(data_dir: DataDir) -> Self {
		Self {
			data_dir,
		}
	}

	pub fn run(&self) -> Result<()> {
		tracing::info!("setup filesystem...");

		match ConfinedDir::try_open_trusted(self.data_dir.as_ref())? {
			Some(dir) => {
				dir.set_self_permissions(DIR_PERMISSION)?;
				tracing::info!("data directory already exists at {}", &self.data_dir);
			},
			None => {
				tracing::info!("creating data directory at {}", &self.data_dir);
				filesystem::create_root_dir(self.data_dir.as_ref())?
			},
		}

		Ok(())
	}
}

pub struct HandleJwtSecret {
	data_dir: DataDir,
	override_secret: Option<JwtSecret>,
}

impl HandleJwtSecret {
	pub fn new(data_dir: DataDir, override_secret: Option<JwtSecret>) -> Self {
		Self {
			data_dir,
			override_secret,
		}
	}

	/// Resolves the JWT signing secret: `JWT_SECRET` when set, otherwise the
	/// `jwt.key` keyfile in the data dir (generated on first run).
	pub fn run(&self) -> Result<JwtSecret> {
		match &self.override_secret {
			Some(secret) => Ok(secret.clone()),
			None => JwtSecret::try_new(cipher::ensure_jwt_keyfile(self.data_dir.as_ref())?),
		}
	}
}

pub struct HandleStore {
	db_path: StoreDbPath,
	keyfile_path: StoreKeyPath,
}

impl HandleStore {
	pub fn new(db_path: StoreDbPath, keyfile_path: StoreKeyPath) -> Self {
		Self {
			db_path,
			keyfile_path,
		}
	}

	/// Opens the encrypted store: keyfile is created on first run, migrations
	/// run, and the handle is returned for the rest of the program.
	pub fn run(&self) -> Result<Database> {
		tracing::info!("opening store at {}", &self.db_path);
		Database::open(&self.db_path, &self.keyfile_path)
	}
}

pub struct HandleCache;

impl HandleCache {
	pub fn new() -> Self {
		Self
	}

	pub fn run(&self) -> CacheRepository {
		tracing::info!("starting cache...");
		CacheRepository::new()
	}
}

pub struct HandleServer {
	config: Config,
	jwt_secret: JwtSecret,
	db: Database,
	cache: CacheRepository,
}

impl HandleServer {
	pub fn new(
		config: Config,
		jwt_secret: JwtSecret,
		db: Database,
		cache: CacheRepository,
	) -> Self {
		Self {
			config,
			jwt_secret,
			db,
			cache,
		}
	}

	pub async fn run(self) -> Result<()> {
		let origins = self.config.allowed_origins.clone();
		let cookie_policy = CookiePolicy::from_origins(&origins);

		// The database handle is shared with the background task workers, so
		// the Arc is built here, before it moves into the server state.
		let db = Arc::new(self.db);

		let setup_token_hash = if first_run(&db).await? {
			let (token, hash) = generate_setup_token()?;

			tracing::info!(
				setup_token = token.expose(),
				"first-run setup token; required to create the admin account"
			);
			Some(hash)
		} else {
			None
		};

		let streams = Arc::new(StreamRegistry::default());
		let limits = Arc::new(self.config.storage_limits());
		let server_state = HttpServerState {
			db: Arc::clone(&db),
			cache: Arc::new(self.cache),
			data_dir: Arc::new(self.config.data_dir.clone()),
			jwt_secret: self.jwt_secret.clone(),
			setup_token_hash,
			allowed_origins: origins,
			cookie_policy,
			trust_proxy: self.config.trust_proxy,
			rate_limits: Arc::new(RateLimitStore::new()),
			assets_dir: self.config.assets_dir.clone(),
			local_models_url: self.config.local_models_url.clone(),
			limits: Arc::clone(&limits),
			streams: Arc::clone(&streams),
		};

		// Periodic workers start with the server: compaction, memory
		// extraction, purge, and stream sweeping run for the process's
		// lifetime.
		spawn_tasks(JobContext {
			db,
			cache: Arc::clone(&server_state.cache),
			data_dir: Arc::clone(&server_state.data_dir),
			local_models_url: self.config.local_models_url.clone(),
			limits: Arc::clone(&limits),
			streams,
		});

		let server = HttpServer::new(
			HttpServerConfig {
				host: self.config.host.clone(),
				port: self.config.port.clone(),
			},
			server_state,
		)
		.await?;

		tracing::info!("listening on {}:{}", self.config.host, self.config.port);

		server.run().await?;

		Ok(())
	}
}
