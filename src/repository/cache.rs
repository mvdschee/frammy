//! Cache: in-memory key-value store for transient data (reset tokens,
//! rate-limit counters).

// In-memory cache, generic key-value shape (CacheRepository surface,
// no Redis backend). Entries die with the process; nothing here must survive a
// restart (reset tokens, rate-limit counters).
use crate::{Error, Result};
use std::{
	collections::HashMap,
	sync::Mutex,
	time::{Duration, Instant},
};

struct Entry {
	value: String,
	expires_at: Instant,
}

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

	/// Increments a counter and sets its TTL on first creation, as one lock
	/// round-trip. Returns the new count and the seconds left until the
	/// counter expires (rate limiting turns the latter into `Retry-After`).
	pub fn increment(&self, key: &str, expiry_secs: u64) -> Result<(u64, u64)> {
		let mut inner = self.inner.lock().map_err(|_| Error::LockPoisoned)?;
		self.sweep(&mut inner);

		let count = match inner.get_mut(key) {
			Some(entry) => {
				entry.value.parse::<u64>().map_err(|_| {
					// the key is request-derived (a client-controlled rate-limit
					// bucket); the error text travels to the client's 500, so
					// it stays static and never quotes the key
					Error::Cache("cache counter value is corrupt".to_string())
				})? + 1
			},
			None => 1,
		};

		let now = Instant::now();
		let expires_at = inner
			.get(key)
			.map(|e| e.expires_at)
			.unwrap_or_else(|| now + Duration::from_secs(expiry_secs));

		inner.insert(
			key.to_string(),
			Entry {
				value: count.to_string(),
				expires_at,
			},
		);

		Ok((count, expires_at.saturating_duration_since(now).as_secs()))
	}

	// drops expired entries; the map only ever holds small live values (cap the
	// rate-limit keys in the handler if abuse becomes possible)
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
