use super::{CacheRepository, MAX_ENTRIES};
use crate::Error;

#[test]
fn cache_caps_live_entries_and_allows_replacing_keys() -> crate::Result<()> {
	let cache = CacheRepository::new();
	for i in 0..MAX_ENTRIES {
		cache.set(&format!("k-{i}"), "v", 60)?;
	}

	// a new key at capacity is refused
	let result = cache.set("overflow", "v", 60);
	assert!(matches!(result, Err(Error::Cache(_))));

	// replacing an existing key still succeeds
	cache.set("k-0", "updated", 60)?;
	assert_eq!(cache.get("k-0")?.as_deref(), Some("updated"));
	Ok(())
}

#[test]
fn cache_set_sweeps_expired_entries_before_the_cap() -> crate::Result<()> {
	let cache = CacheRepository::new();
	for i in 0..(MAX_ENTRIES - 1) {
		cache.set(&format!("k-{i}"), "v", 60)?;
	}
	// fills the last slot, then has already expired by the next set
	cache.set("ephemeral", "v", 0)?;

	cache.set("fresh", "v", 60)?;
	assert_eq!(cache.get("fresh")?.as_deref(), Some("v"));
	assert!(cache.get("ephemeral")?.is_none());
	Ok(())
}
