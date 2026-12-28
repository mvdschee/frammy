// In-memory cache, generic key-value shape (CacheRepository surface,
// no Redis backend). Entries die with the process; nothing here must survive a
// restart (live preview token ids).
use crate::{Error, Result};
use std::{
	collections::HashMap,
	sync::Mutex,
	time::{Duration, Instant},
};

/// Upper bound on live entries; expired entries are swept before the cap is
/// checked, so only unexpired entries count.
const MAX_ENTRIES: usize = 10_000;

struct Entry {
	value: String,
	expires_at: Instant,
}

#[cfg(test)]
#[path = "cache.test.rs"]
mod tests;

pub struct CacheRepository {
	inner: Mutex<HashMap<String, Entry>>,
}

impl CacheRepository {
	pub fn new() -> Self {
		Self {
			inner: Mutex::new(HashMap::new()),
		}
	}

	pub fn get(&self, key: &str) -> Result<Option<String>> {
		let mut inner = self.inner.lock().map_err(|_| Error::LockPoisoned)?;
		self.sweep(&mut inner);
		Ok(inner.get(key).map(|e| e.value.clone()))
	}

	pub fn set(&self, key: &str, value: &str, expiry_secs: u64) -> Result<()> {
		let mut inner = self.inner.lock().map_err(|_| Error::LockPoisoned)?;
		self.sweep(&mut inner);
		if !inner.contains_key(key) && inner.len() >= MAX_ENTRIES {
			return Err(Error::Cache("cache entry limit reached".to_string()));
		}
		inner.insert(
			key.to_string(),
			Entry {
				value: value.to_string(),
				expires_at: Instant::now() + Duration::from_secs(expiry_secs),
			},
		);
		Ok(())
	}

	pub fn delete(&self, key: &str) -> Result<()> {
		let mut inner = self.inner.lock().map_err(|_| Error::LockPoisoned)?;
		inner.remove(key);
		Ok(())
	}

	// drops expired entries
	fn sweep(&self, inner: &mut HashMap<String, Entry>) {
		let now = Instant::now();
		inner.retain(|_, entry| entry.expires_at > now);
	}

	// "take": one-time read that also deletes the entry.
	pub fn take(&self, key: &str) -> Result<Option<String>> {
		let mut inner = self.inner.lock().map_err(|_| Error::LockPoisoned)?;
		self.sweep(&mut inner);
		Ok(inner.remove(key).map(|e| e.value))
	}
}
