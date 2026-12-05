use crate::{
	Error, Result,
	core::{
		handlers::auth::rate_limit,
		models::providers::{
			ConfiguredProviders, ProviderApiKey, ProviderId, ProviderKeyRecord, ProviderKeyStatus,
		},
	},
	repository::{CacheRepository, Database, DbValue, schemas},
};
use chrono::Utc;
use std::time::Duration;
use uuid::Uuid;

const KEY_LIMIT: u32 = 10;
const KEY_WINDOW: Duration = Duration::from_secs(60);

/// Stores (or replaces) the key for `provider`.
pub fn set_key(
	db: &Database,
	cache: &CacheRepository,
	user_id: Uuid,
	provider: &ProviderId,
	api_key: &ProviderApiKey,
) -> Result<()> {
	rate_limit(cache, &format!("provider-keys:{user_id}"), KEY_LIMIT, KEY_WINDOW)?;

	if api_key.trim().is_empty() {
		return Err(Error::Chat("api key must not be empty".to_string()));
	}

	db.execute(
		schemas::PROVIDER_KEYS_UPSERT,
		vec![
			DbValue::Text(user_id.to_string()),
			DbValue::Text(provider.to_string()),
			DbValue::Text(api_key.to_string()),
			DbValue::Text(Utc::now().to_rfc3339()),
		],
	)?;
	Ok(())
}

/// Presence-only status: `[{"provider": "openrouter", "set": true}, ...]`.
pub fn key_status(db: &Database, user_id: Uuid) -> Result<Vec<ProviderKeyStatus>> {
	let configured: ConfiguredProviders = db.get_records(
		schemas::PROVIDER_KEYS_LIST_PROVIDERS,
		vec![DbValue::Text(user_id.to_string())],
	)?;
	Ok(configured
		.into_iter()
		.map(|p| ProviderKeyStatus {
			provider: p.0,
			set: true,
		})
		.collect())
}

/// Loads the stored key for the provider, or errors if none.
pub fn load_key(db: &Database, user_id: Uuid, provider: &ProviderId) -> Result<ProviderApiKey> {
	let record: Option<ProviderKeyRecord> = db.get_record(
		schemas::PROVIDER_KEYS_FIND,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(provider.to_string())],
	)?;

	record
		.map(|r| r.api_key)
		.ok_or_else(|| Error::NotFound(format!("no api key configured for provider {provider}")))
}

/// Removes the stored key.
pub fn delete_key(
	db: &Database,
	cache: &CacheRepository,
	user_id: Uuid,
	provider: &ProviderId,
) -> Result<()> {
	rate_limit(cache, &format!("provider-keys:{user_id}"), KEY_LIMIT, KEY_WINDOW)?;

	let deleted = db.execute(
		schemas::PROVIDER_KEYS_DELETE,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(provider.to_string())],
	)?;
	if deleted == 0 {
		return Err(Error::NotFound(format!("no api key configured for provider {provider}")));
	}
	Ok(())
}
