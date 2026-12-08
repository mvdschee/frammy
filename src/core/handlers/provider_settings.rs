use crate::{
	Error, Result,
	core::{
		handlers::auth::rate_limit,
		models::{
			provider_settings::{
				AllowedModel, AllowedModelRecord, Enabled, InstanceSettingRecord, ProviderSettings,
				ProviderSettingsRecord, ZeroRetention,
			},
			providers::ProviderId,
			settings::{Settings, UserSettings},
		},
	},
	repository::{CacheRepository, Database, DbValue, schemas},
};
use chrono::Utc;
use std::time::Duration;
use uuid::Uuid;

const KEY_LIMIT: u32 = 10;
const KEY_WINDOW: Duration = Duration::from_secs(60);

/// The single `instance_settings` row holding the scalar settings JSON.
const SETTINGS_KEY: &str = "settings";

/// Parses the stored settings blob. Only reached with a value this server
/// wrote, so a parse failure means corrupted stored data.
fn parse_user_settings(json: &str) -> Result<UserSettings> {
	serde_json::from_str(json).map_err(|e| Error::Database(format!("invalid stored settings: {e}")))
}

/// Reads the whole per-user settings document: the provider configuration
/// (settings rows with each provider's compacting model, joined with their
/// allowed-model lists) plus the scalar settings blob.
pub fn get_settings(db: &Database, user_id: Uuid) -> Result<Settings> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	let models: Vec<AllowedModelRecord> =
		db.get_records(schemas::ALLOWED_MODELS_LIST, vec![DbValue::Text(user_id.to_string())])?;

	let mut providers = records
		.into_iter()
		.map(|r| ProviderSettings {
			provider: r.provider,
			enabled: r.enabled,
			zero_retention: r.zero_retention,
			compaction_model: r.compaction_model,
			models: Vec::new(),
		})
		.collect::<Vec<_>>();

	for record in models {
		if let Some(provider) = providers.iter_mut().find(|p| p.provider == record.provider) {
			provider.models.push(record.model);
		}
	}

	let rows: Vec<InstanceSettingRecord> =
		db.get_records(schemas::INSTANCE_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	let user = match rows.into_iter().find(|r| r.key == SETTINGS_KEY) {
		Some(row) => parse_user_settings(&row.value)?,
		None => UserSettings::default(),
	};

	Ok(Settings {
		providers,
		user,
	})
}

/// Full replace of the user's settings document. Provider rows are upserted,
/// each allowed-model list is deleted and reinserted, the compacting model
/// row is upserted or removed, and the scalar part is stored as one JSON
/// blob (removed when empty).
pub fn update_settings(
	db: &Database,
	cache: &CacheRepository,
	user_id: Uuid,
	settings: &Settings,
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

	db.execute(
		schemas::INSTANCE_SETTINGS_DELETE,
		vec![user(), DbValue::Text(SETTINGS_KEY.to_string())],
	)?;
	if !settings.user.is_empty() {
		let json = serde_json::to_string(&settings.user)
			.map_err(|e| Error::Database(format!("serialize settings: {e}")))?;
		db.execute(
			schemas::INSTANCE_SETTINGS_UPSERT,
			vec![user(), DbValue::Text(SETTINGS_KEY.to_string()), DbValue::Text(json)],
		)?;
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
