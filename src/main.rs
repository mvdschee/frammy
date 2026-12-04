use crate::core::{
	models::config::Config,
	setup::{HandleFileSystem, HandleLogging},
};
pub use error::{Error, Result};

mod config;
mod core;
pub mod error;
mod services;
mod utils;

#[tokio::main]
async fn main() -> Result<()> {
	// errors out if any critical environment variables are absent
	let config = Config::init()?;

	let logging_handler = HandleLogging::new(config.log_level.clone());
	logging_handler.init();

	tracing::info!("MAIN: System Initializing...");

	let fs_handler = HandleFileSystem::new(config.data_dir.clone(), config.store_path.clone());
	fs_handler.run()?;

	Err(Error::MainLoopClosed)
}
