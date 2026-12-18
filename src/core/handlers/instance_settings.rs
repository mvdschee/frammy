use crate::{
	Error, Result,
	core::models::{
		providers::ProviderId,
		settings::{
			AllowedModel, ContextWindow, InstanceSettingRecord, InstanceSettings, ZeroRetention,
		},
	},
	repository::{Database, DbValue, schemas},
};

/// The single `instance_kv` row holding the instance settings JSON.
const SETTINGS_KEY: &str = "settings";

/// Parses the stored settings blob. Only reached with a value this server
/// wrote, so a parse failure means corrupted stored data.
fn parse_instance_settings(json: &str) -> Result<InstanceSettings> {
	serde_json::from_str(json).map_err(|e| Error::Database(format!("invalid stored settings: {e}")))
}

/// Reads the whole instance settings document from its one JSON blob: the
/// provider configuration (on/off, zero-retention preference, allowed
/// models, compacting model) plus the default-model choices.
pub fn get_settings(db: &Database) -> Result<InstanceSettings> {
	let rows: Vec<InstanceSettingRecord> = db.get_records(schemas::INSTANCE_KV_LIST, vec![])?;

	match rows.into_iter().find(|r| r.key == SETTINGS_KEY) {
		Some(row) => parse_instance_settings(&row.value),
		None => Ok(InstanceSettings::default()),
	}
}

/// Full replace of the instance settings document, stored as one JSON blob
/// (removed when empty). Admin-only: the router gates the PUT.
pub fn update_settings(db: &Database, settings: &InstanceSettings) -> Result<()> {
	if settings.is_empty() {
		db.execute(schemas::INSTANCE_KV_DELETE, vec![DbValue::Text(SETTINGS_KEY.to_string())])?;
		return Ok(());
	}

	let json = serde_json::to_string(settings)
		.map_err(|e| Error::Database(format!("serialize settings: {e}")))?;
	db.execute(
		schemas::INSTANCE_KV_UPSERT,
		vec![DbValue::Text(SETTINGS_KEY.to_string()), DbValue::Text(json)],
	)?;
	Ok(())
}

/// Live model list from the provider. The user's key is passed when stored;
/// providers whose listing is not public (Runware) require it.
pub use crate::services::providers::list_models;

/// The locally saved context window for `model` on `provider`, filled by the
/// admin model picker (live listing or manual entry for local models).
pub fn load_context_window(
	db: &Database,
	provider: &ProviderId,
	model: &AllowedModel,
) -> Result<Option<ContextWindow>> {
	let settings = get_settings(db)?;
	Ok(settings
		.providers
		.iter()
		.find(|p| &p.provider == provider)
		.and_then(|p| p.context_windows.get(model).copied()))
}

/// Loads the compacting model configured for `provider`, if any. Compaction
/// and title generation read this so a conversation on one provider is
/// compacted by that provider's own model.
pub fn load_compaction_model(db: &Database, provider: &ProviderId) -> Result<Option<AllowedModel>> {
	let settings = get_settings(db)?;
	Ok(settings
		.providers
		.iter()
		.find(|p| &p.provider == provider)
		.and_then(|p| p.compaction_model.clone()))
}

/// Zero-retention preference for `provider`: the stored flag, or the default
/// (`true`) when the provider is unconfigured. Chat requests route on this.
pub fn provider_zero_retention(db: &Database, provider: &ProviderId) -> Result<ZeroRetention> {
	let settings = get_settings(db)?;
	Ok(settings
		.providers
		.iter()
		.find(|p| &p.provider == provider)
		.map(|p| p.zero_retention)
		.unwrap_or(ZeroRetention::new(true)))
}
