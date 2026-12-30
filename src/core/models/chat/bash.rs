//! Bash tool argument types: the shell command and how long it may run.

use crate::{Error, Result, newtype};
use std::time::Duration;

/// Max bytes accepted in a `bash` command.
const COMMAND_MAX_BYTES: usize = 16 * 1024;
/// Seconds a `bash` command runs by default, and at most.
pub const TIMEOUT_DEFAULT_SECS: u64 = 120;
pub const TIMEOUT_MAX_SECS: u64 = 600;

newtype!(
	/// A `bash` shell command: non-empty, bounded. Construction is the
	/// validation; the command runs verbatim through `sh -c`.
	BashCommand(String)
);

impl BashCommand {
	pub fn try_new(raw: &str) -> Result<Self> {
		if raw.trim().is_empty() {
			return Err(Error::Chat("bash command must not be empty".to_string()));
		}
		if raw.len() > COMMAND_MAX_BYTES {
			return Err(Error::Chat(format!(
				"bash command too long (max {COMMAND_MAX_BYTES} bytes)"
			)));
		}
		Ok(Self(raw.to_string()))
	}
}

newtype!(
	/// How long a `bash` command may run before its process group is
	/// killed, in bounded seconds. Construction is the validation.
	BashTimeout(u64)
);

impl BashTimeout {
	/// Builds from model-supplied seconds.
	pub fn try_new(seconds: u64) -> Result<Self> {
		if seconds == 0 || seconds > TIMEOUT_MAX_SECS {
			return Err(Error::Chat(format!(
				"bash timeout must be between 1 and {TIMEOUT_MAX_SECS} seconds"
			)));
		}
		Ok(Self(seconds))
	}

	/// The bounded default, for calls that do not send a timeout.
	pub const fn default() -> Self {
		Self(TIMEOUT_DEFAULT_SECS)
	}

	pub const fn duration(&self) -> Duration {
		Duration::from_secs(self.0)
	}
}

#[cfg(test)]
#[path = "bash.test.rs"]
mod test;
