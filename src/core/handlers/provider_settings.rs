use crate::{
	Result,
	core::{
		handlers::auth::rate_limit,
		models::{
			provider_settings::{
				AllowedModel, AllowedModelRecord, INSTANCE_SETTING_COMPACTION_MODEL,
				InstanceSettingRecord, InstanceSettings, ProviderSettings, ProviderSettingsRecord,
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

/// Reads the whole per-user provider configuration: settings rows joined with
/// their allowed-model lists, plus the compacting model if set.
pub fn get_settings(db: &Database, user_id: Uuid) -> Result<InstanceSettings> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	let models: Vec<AllowedModelRecord> =
		db.get_records(schemas::ALLOWED_MODELS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	let scalars: Vec<InstanceSettingRecord> =
		db.get_records(schemas::INSTANCE_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;

	let mut settings = InstanceSettings {
		providers: records
			.into_iter()
			.map(|r| ProviderSettings {
				provider: r.provider,
				enabled: r.enabled,
				zero_retention: r.zero_retention,
				models: Vec::new(),
			})
			.collect(),
		compaction_model: None,
	};

	for record in models {
		if let Some(provider) =
			settings.providers.iter_mut().find(|p| p.provider == record.provider)
		{
			provider.models.push(record.model);
		}
	}

	settings.compaction_model = scalars
		.iter()
		.find(|s| s.key == INSTANCE_SETTING_COMPACTION_MODEL)
		.map(|s| AllowedModel::try_new(&s.value))
		.transpose()?;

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
				DbValue::Integer(i64::from(provider.enabled)),
				DbValue::Integer(i64::from(provider.zero_retention)),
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

	let key = || DbValue::Text(INSTANCE_SETTING_COMPACTION_MODEL.to_string());
	match &settings.compaction_model {
		Some(model) => {
			db.execute(
				schemas::INSTANCE_SETTINGS_UPSERT,
				vec![user(), key(), DbValue::Text(model.to_string())],
			)?;
		},
		None => {
			db.execute(schemas::INSTANCE_SETTINGS_DELETE, vec![user(), key()])?;
		},
	}

	Ok(())
}

/// Live model list from the provider. Needs no stored key.
pub async fn list_models(
	provider: &ProviderId,
) -> Result<Vec<crate::services::providers::ModelInfo>> {
	crate::services::providers::list_models(provider).await
}

/// Loads the compacting model for the user, if one is configured and the model
/// is allowed for one of the enabled providers. Compaction reads this.
pub fn load_compaction_model(db: &Database, user_id: Uuid) -> Result<Option<AllowedModel>> {
	let scalars: Vec<InstanceSettingRecord> =
		db.get_records(schemas::INSTANCE_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	scalars
		.iter()
		.find(|s| s.key == INSTANCE_SETTING_COMPACTION_MODEL)
		.map(|s| AllowedModel::try_new(&s.value))
		.transpose()
}

/// True when `provider` is enabled for the user. Chat creation checks this.
pub fn provider_enabled(db: &Database, user_id: Uuid, provider: &str) -> Result<bool> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	Ok(records.iter().any(|r| r.provider.as_str() == provider && r.enabled))
}

/// Zero-retention preference for `provider`: the stored flag, or `true` (the
/// default) when no row exists yet. Chat requests route on this.
pub fn provider_zero_retention(db: &Database, user_id: Uuid, provider: &str) -> Result<bool> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_SETTINGS_LIST, vec![DbValue::Text(user_id.to_string())])?;
	Ok(records
		.iter()
		.find(|r| r.provider.as_str() == provider)
		.map(|r| r.zero_retention)
		.unwrap_or(true))
}
