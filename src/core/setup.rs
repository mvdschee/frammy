use crate::{
	Error, Result,
	config::DIR_PERMISSION,
	core::models::config::{Config, LogLevel, WorkspaceDir},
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
	workspace_dir: WorkspaceDir,
}

impl HandleFileSystem {
	pub fn new(workspace_dir: WorkspaceDir) -> Self {
		Self {
			workspace_dir,
		}
	}

	pub fn run(&self) -> Result<()> {
		tracing::info!("setup filesystem...");

		// foxguard: ignore[rs/no-path-traversal]
		// no user input is used here, so we can safely use Path::new directly
		if !Path::new(self.workspace_dir.as_str()).exists() {
			tracing::info!("creating cert directory at {}", &self.workspace_dir);
			DirBuilder::new()
				.recursive(true)
				.mode(DIR_PERMISSION)
				.create(self.workspace_dir.as_str())?;
		} else {
			tracing::info!("cert directory already exists at {}", &self.workspace_dir);
		}

		Ok(())
	}
}
