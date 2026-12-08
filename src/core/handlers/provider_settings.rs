use crate::{
	Error, Result,
	core::models::{
		provider_settings::{
			AllowedModel, AllowedModelRecord, Enabled, InstanceSettingRecord, ProviderSettings,
			ProviderSettingsRecord, ZeroRetention,
		},
		providers::ProviderId,
		settings::{InstanceSettings, Settings},
	},
	repository::{Database, DbValue, schemas},
};
use chrono::Utc;

/// The single `instance_kv` row holding the scalar settings JSON.
const SETTINGS_KEY: &str = "settings";

/// Parses the stored settings blob. Only reached with a value this server
/// wrote, so a parse failure means corrupted stored data.
fn parse_instance_settings(json: &str) -> Result<InstanceSettings> {
	serde_json::from_str(json).map_err(|e| Error::Database(format!("invalid stored settings: {e}")))
}

/// Reads the whole instance settings document: the provider configuration
/// (config rows with each provider's compacting model, joined with their
/// allowed-model lists) plus the scalar settings blob.
pub fn get_settings(db: &Database) -> Result<Settings> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_CONFIG_LIST, vec![])?;
	let models: Vec<AllowedModelRecord> = db.get_records(schemas::ALLOWED_MODELS_LIST, vec![])?;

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

	let rows: Vec<InstanceSettingRecord> = db.get_records(schemas::INSTANCE_KV_LIST, vec![])?;
	let instance = match rows.into_iter().find(|r| r.key == SETTINGS_KEY) {
		Some(row) => parse_instance_settings(&row.value)?,
		None => InstanceSettings::default(),
	};

	Ok(Settings {
		providers,
		instance,
	})
}

/// Full replace of the instance settings document. Provider rows are upserted,
/// each allowed-model list is deleted and reinserted, the compacting model
/// row is upserted or removed, and the scalar part is stored as one JSON
/// blob (removed when empty). Admin-only: the router gates the PUT.
pub fn update_settings(db: &Database, settings: &Settings) -> Result<()> {
	let now = Utc::now().to_rfc3339();

	for provider in &settings.providers {
		db.execute(
			schemas::PROVIDER_CONFIG_UPSERT,
			vec![
				DbValue::Text(provider.provider.to_string()),
				DbValue::Integer(i64::from(*provider.enabled)),
				DbValue::Integer(i64::from(*provider.zero_retention)),
				DbValue::from_option_text(
					provider.compaction_model.as_ref().map(|m| m.to_string()),
				),
				DbValue::Text(now.clone()),
			],
		)?;

		let provider_id = DbValue::Text(provider.provider.to_string());
		db.execute(schemas::ALLOWED_MODELS_DELETE_FOR_PROVIDER, vec![provider_id])?;
		for model in &provider.models {
			db.execute(
				schemas::ALLOWED_MODELS_INSERT,
				vec![
					DbValue::Text(provider.provider.to_string()),
					DbValue::Text(model.to_string()),
				],
			)?;
		}
	}

	db.execute(schemas::INSTANCE_KV_DELETE, vec![DbValue::Text(SETTINGS_KEY.to_string())])?;
	if !settings.instance.is_empty() {
		let json = serde_json::to_string(&settings.instance)
			.map_err(|e| Error::Database(format!("serialize settings: {e}")))?;
		db.execute(
			schemas::INSTANCE_KV_UPSERT,
			vec![DbValue::Text(SETTINGS_KEY.to_string()), DbValue::Text(json)],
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
pub fn load_compaction_model(db: &Database, provider: &str) -> Result<Option<AllowedModel>> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_CONFIG_LIST, vec![])?;
	Ok(records
		.iter()
		.find(|r| r.provider.as_str() == provider)
		.and_then(|r| r.compaction_model.clone()))
}

/// Zero-retention preference for `provider`: the stored flag, or `true` (the
/// default) when no row exists yet. Chat requests route on this.
pub fn provider_zero_retention(db: &Database, provider: &str) -> Result<bool> {
	let records: Vec<ProviderSettingsRecord> =
		db.get_records(schemas::PROVIDER_CONFIG_LIST, vec![])?;
	Ok(records
		.iter()
		.find(|r| r.provider.as_str() == provider)
		.map(|r| *r.zero_retention)
		.unwrap_or(true))
}
