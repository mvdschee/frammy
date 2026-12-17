use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		providers::{
			ConfiguredProviders, KeySet, ProviderApiKey, ProviderId, ProviderKeyRecord,
			ProviderKeyStatus,
		},
	},
	repository::{Database, DbValue, schemas},
};
use chrono::Utc;

#[cfg(test)]
#[path = "providers.test.rs"]
mod tests;

/// Stores (or replaces) the key for `provider`.
pub fn set_key(
	db: &Database,
	user_id: UserId,
	provider: &ProviderId,
	api_key: &ProviderApiKey,
) -> Result<()> {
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
