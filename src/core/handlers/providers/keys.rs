use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		providers::keys::{
			ConfiguredProviders, KeySet, MAX_PROVIDER_KEYS_PER_USER, ProviderApiKey, ProviderId,
			ProviderKeyRecord, ProviderKeyStatus,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
};
use chrono::Utc;
use rusqlite::params_from_iter;

#[cfg(test)]
#[path = "keys.test.rs"]
mod tests;

/// Stores (or replaces) the key for `provider`. The key arrives validated
/// (`ProviderApiKey::try_new`); `new` is the internal no-key sentinel only.
/// Replacing a provider's existing key always fits; adding a new provider
/// past the per-account cap fails without touching the store.
pub fn set_key(
	db: &Database,
	user_id: UserId,
	provider: &ProviderId,
	api_key: &ProviderApiKey,
) -> Result<()> {
	db.with_immediate_transaction(|tx| {
		let other_keys: i64 = tx.query_row(
			schemas::PROVIDER_KEYS_COUNT_OTHER,
			params_from_iter(vec![
				DbValue::Text(user_id.to_string()),
				DbValue::Text(provider.to_string()),
			]),
			|row| row.get(0),
		)?;
		if other_keys >= MAX_PROVIDER_KEYS_PER_USER as i64 {
			return Err(Error::Conflict(format!(
				"at most {MAX_PROVIDER_KEYS_PER_USER} provider keys per account"
			)));
		}
		tx.execute(
			schemas::PROVIDER_KEYS_UPSERT,
			params_from_iter(vec![
				DbValue::Text(user_id.to_string()),
				DbValue::Text(provider.to_string()),
				DbValue::Text(api_key.expose().to_string()),
				DbValue::Text(Utc::now().to_rfc3339()),
			]),
		)?;
		Ok(())
	})
}

/// Presence-only status: `[{"provider": "openrouter", "set": true}, ...]`.
pub fn key_status(db: &Database, user_id: UserId) -> Result<Vec<ProviderKeyStatus>> {
	let configured: ConfiguredProviders = db.get_records(
		schemas::PROVIDER_KEYS_LIST_PROVIDERS,
		vec![DbValue::Text(user_id.to_string())],
	)?;
	Ok(configured
		.into_iter()
		.map(|p| ProviderKeyStatus {
			provider: p.0,
			set: KeySet::new(true),
		})
		.collect())
}

/// Loads the stored key for the provider, or errors if none.
pub fn load_key(db: &Database, user_id: UserId, provider: &ProviderId) -> Result<ProviderApiKey> {
	let record: Option<ProviderKeyRecord> = db.get_record(
		schemas::PROVIDER_KEYS_FIND,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(provider.to_string())],
	)?;

	record
		.map(|r| r.api_key)
		.ok_or_else(|| Error::NotFound(format!("no api key configured for provider {provider}")))
}

/// The stored key for the provider, or an empty key when none is set —
/// providers that need no key (local models) still construct. Storage
/// errors other than a missing key propagate, so a database problem is
/// never mistaken for "no key".
pub fn load_key_or_empty(
	db: &Database,
	user_id: UserId,
	provider: &ProviderId,
) -> Result<ProviderApiKey> {
	match load_key(db, user_id, provider) {
		Ok(key) => Ok(key),
		Err(Error::NotFound(_)) => Ok(ProviderApiKey::new(String::new())),
		Err(e) => Err(e),
	}
}

/// Removes the stored key.
pub fn delete_key(db: &Database, user_id: UserId, provider: &ProviderId) -> Result<()> {
	let deleted = db.execute(
		schemas::PROVIDER_KEYS_DELETE,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(provider.to_string())],
	)?;
	if deleted == 0 {
		return Err(Error::NotFound(format!("no api key configured for provider {provider}")));
	}
	Ok(())
}
