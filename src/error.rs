use thiserror::Error as DisplayError;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(DisplayError, Debug)]
pub enum Error {
	#[error("environment: `{0}` is not set")]
	Env(String),

	#[error("main loop closed")]
	MainLoopClosed,

	#[error("file system error: {0}")]
	FileSystem(String),

	#[error("IO error: {0}")]
	Io(#[from] std::io::Error),

	#[error("config error: {0}")]
	Config(String),

	#[error("unknown error")]
	Unknown,
}
