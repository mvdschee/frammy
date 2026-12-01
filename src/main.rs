mod error;
mod utils;

fn main() -> error::Result<()> {
	Err(error::Error::MainLoopClosed)
}
