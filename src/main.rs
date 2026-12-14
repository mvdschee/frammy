//! Entry point: initializes the config, logging, filesystem, store, cache,
//! and web server.

use crate::core::{
	models::config::Config,
	setup::{HandleCache, HandleFileSystem, HandleLogging, HandleServer, HandleStore},
};
pub use error::{Error, Result};

mod config;
mod core;
pub mod error;
mod repository;
mod services;
mod utils;

#[tokio::main]
async fn main() -> Result<()> {
	// errors out if any critical environment variables are absent
	let config = Config::init()?;

	let logging_handler = HandleLogging::new(config.log_level.clone());
	logging_handler.init();

	tracing::info!("MAIN: System Initializing...");

	let fs_handler = HandleFileSystem::new(config.data_dir.clone());
	fs_handler.run()?;

	let store_handler = HandleStore::new(config.db_path.clone(), config.keyfile_path.clone());
	let store = store_handler.run()?;

	let cache_handler = HandleCache::new();
	let cache = cache_handler.run();

	let server_handler = HandleServer::new(config, store, cache);
	server_handler.run().await?;

	Err(Error::MainLoopClosed)
}
