use crate::{
	Result,
	core::{
		handlers::auth::rate_limit,
		models::{
			provider_settings::{
				AllowedModel, AllowedModelRecord, Enabled, InstanceSettings, ProviderSettings,
				ProviderSettingsRecord, ZeroRetention,
			},
			providers::ProviderId,
		},
	},
	repository::{CacheRepository, Database, DbValue, schemas},
};
use chrono::Utc;
use std::time::Duration;
use uuid::Uuid;

const KEY_LIMIT: u32 = 10;
const KEY_WINDOW: Duration = Duration::from_secs(60);

/// Reads the whole per-user provider configuration: settings rows (with each
/// provider's compacting model) joined with their allowed-model lists.
pub fn get_settings(db: &Database, user_id: Uuid) -> Result<InstanceSettings> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	let models: Vec<AllowedModelRecord> =
		db.get_records(schemas::ALLOWED_MODELS_LIST, vec![DbValue::Text(user_id.to_string())])?;

	let mut settings = InstanceSettings {
		providers: records
			.into_iter()
			.map(|r| ProviderSettings {
				provider: r.provider,
				enabled: r.enabled,
				zero_retention: r.zero_retention,
				compaction_model: r.compaction_model,
				models: Vec::new(),
			})
			.collect(),
	};

	for record in models {
		if let Some(provider) =
			settings.providers.iter_mut().find(|p| p.provider == record.provider)
		{
			provider.models.push(record.model);
		}
	}

	Ok(settings)
}

/// Full replace of the user's provider configuration. Provider rows are
/// upserted, each allowed-model list is deleted and reinserted, and the
/// compacting model row is upserted or removed.
pub fn update_settings(
	db: &Database,
	cache: &CacheRepository,
	user_id: Uuid,
	settings: &InstanceSettings,
) -> Result<()> {
	rate_limit(cache, &format!("provider-settings:{user_id}"), KEY_LIMIT, KEY_WINDOW)?;

	// DbValue is not Clone, so build the repeated params fresh each time.
	let user = || DbValue::Text(user_id.to_string());
	let now = Utc::now().to_rfc3339();

	for provider in &settings.providers {
		db.execute(
			schemas::PROVIDER_SETTINGS_UPSERT,
			vec![
				user(),
				DbValue::Text(provider.provider.to_string()),
				DbValue::Integer(i64::from(*provider.enabled)),
				DbValue::Integer(i64::from(*provider.zero_retention)),
				DbValue::from_option_text(
					provider.compaction_model.as_ref().map(|m| m.to_string()),
				),
				DbValue::Text(now.clone()),
			],
		)?;

		let provider_id = || DbValue::Text(provider.provider.to_string());
		db.execute(schemas::ALLOWED_MODELS_REPLACE_FOR_PROVIDER, vec![user(), provider_id()])?;
		for model in &provider.models {
			db.execute(
				schemas::ALLOWED_MODELS_INSERT,
				vec![user(), provider_id(), DbValue::Text(model.to_string())],
			)?;
		}
	}

	Ok(())
}

/// Live model list from the provider. Needs no stored key.
pub async fn list_models(
	provider: &ProviderId,
) -> Result<Vec<crate::services::providers::ModelInfo>> {
	crate::services::providers::list_models(provider).await
}

/// Loads the compacting model configured for `provider`, if any. Compaction
/// and title generation read this so a conversation on one provider is
/// compacted by that provider's own model.
pub fn load_compaction_model(
	db: &Database,
	user_id: Uuid,
	provider: &str,
) -> Result<Option<AllowedModel>> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	Ok(records
		.iter()
		.find(|r| r.provider.as_str() == provider)
		.and_then(|r| r.compaction_model.clone()))
}

/// True when `provider` is enabled for the user. Chat creation checks this.
pub fn provider_enabled(db: &Database, user_id: Uuid, provider: &str) -> Result<bool> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	Ok(records.iter().any(|r| r.provider.as_str() == provider && *r.enabled))
}

/// Zero-retention preference for `provider`: the stored flag, or `true` (the
/// default) when no row exists yet. Chat requests route on this.
pub fn provider_zero_retention(db: &Database, user_id: Uuid, provider: &str) -> Result<bool> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	Ok(records
		.iter()
		.find(|r| r.provider.as_str() == provider)
		.map(|r| *r.zero_retention)
		.unwrap_or(true))
}
