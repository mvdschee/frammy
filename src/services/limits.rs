//! Process-wide concurrency gates for bounded CPU and external-process work.

use crate::{Error, Result};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Async counting gate: at most the configured number of holders run at once;
/// callers wait for a free permit.
pub struct AsyncGate {
	semaphore: Arc<Semaphore>,
}

impl AsyncGate {
	pub fn new(permits: usize) -> Self {
		Self {
			semaphore: Arc::new(Semaphore::new(permits)),
		}
	}

	pub async fn acquire(&self) -> Result<OwnedSemaphorePermit> {
		Arc::clone(&self.semaphore).acquire_owned().await.map_err(|_| Error::Unknown)
	}
}

/// Blocking counting gate for work already running on a blocking thread.
pub struct BlockingGate {
	free: Mutex<usize>,
	ready: Condvar,
}

pub struct BlockingPermit {
	gate: Arc<BlockingGate>,
}

impl BlockingGate {
	pub fn new(permits: usize) -> Arc<Self> {
		Arc::new(Self {
			free: Mutex::new(permits),
			ready: Condvar::new(),
		})
	}

	pub fn try_acquire(self: &Arc<Self>) -> Option<BlockingPermit> {
		let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
		if *free == 0 {
			return None;
		}
		*free -= 1;
		Some(BlockingPermit {
			gate: Arc::clone(self),
		})
	}

	pub fn acquire(self: &Arc<Self>) -> BlockingPermit {
		let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
		while *free == 0 {
			free = self.ready.wait(free).unwrap_or_else(PoisonError::into_inner);
		}
		*free -= 1;
		BlockingPermit {
			gate: Arc::clone(self),
		}
	}
}

impl Drop for BlockingPermit {
	fn drop(&mut self) {
		let mut free = self.gate.free.lock().unwrap_or_else(PoisonError::into_inner);
		*free = free.saturating_add(1);
		self.gate.ready.notify_one();
	}
}

#[cfg(test)]
#[path = "limits.test.rs"]
mod tests;
