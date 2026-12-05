use crate::{
	Result,
	config::DIR_PERMISSION,
	core::{
		handlers::filesystem::{check_path_exists, create_dir},
		models::config::{Config, DataDir, LogLevel, StoreDbPath, StoreKeyPath},
	},
	repository::{CacheRepository, Database},
};
use std::{fs::DirBuilder, os::unix::fs::DirBuilderExt};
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

		if !check_path_exists(&self.data_dir) {
			tracing::info!("creating data directory at {}", &self.data_dir);
			create_dir(&self.data_dir)?
		} else {
			tracing::info!("data directory already exists at {}", &self.data_dir);
		}

		Ok(())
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

	pub fn run(&self) -> Result<CacheRepository> {
		tracing::info!("starting cache...");
		Ok(CacheRepository::new())
	}
}
