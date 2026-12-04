use crate::{
	Error, Result,
	config::DIR_PERMISSION,
	core::{
		handlers::filesystem::{check_path_exists, create_dir, write_file},
		models::config::{Config, DataDir, LogLevel, StorePath},
	},
};
use std::{fs::DirBuilder, os::unix::fs::DirBuilderExt, path::Path};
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
	store_path: StorePath,
}

impl HandleFileSystem {
	pub fn new(data_dir: DataDir, store_path: StorePath) -> Self {
		Self {
			data_dir,
			store_path,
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

		if !check_path_exists(&self.store_path) {
			tracing::info!("creating store at {}", &self.store_path);
			write_file(&self.store_path, "{}".as_bytes())?;
		} else {
			tracing::info!("store already exists at {}", &self.store_path);
		}

		Ok(())
	}
}
