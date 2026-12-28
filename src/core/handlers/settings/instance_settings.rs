use crate::{
	Error, Result,
	core::{
		handlers::settings::user_settings as user_settings_core,
		models::{
			auth::UserId,
			providers::keys::{LOCAL_PROVIDER_ID, ProviderId},
			settings::{
				AllowedModel, ContextWindow, InstanceSettingRecord, InstanceSettings, ZeroRetention,
			},
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::search::RegisteredSearchProvider,
	utils::json_error_location,
};

/// The single `instance_kv` row holding the instance settings JSON.
const SETTINGS_KEY: &str = "settings";

/// Parses the stored settings blob. Only reached with a value this server
/// wrote, so a parse failure means corrupted stored data.
fn parse_instance_settings(json: &str) -> Result<InstanceSettings> {
	serde_json::from_str(json).map_err(|e| {
		Error::Database(format!("invalid stored settings at {}", json_error_location(&e)))
	})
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

/// Rejects a provider/model pair the instance settings do not allow: the
/// provider must have a saved enabled entry with a nonempty allowed-model
/// list containing `model`. Fresh or cleared settings fail closed — there is
/// no bypass for an unconfigured instance, so the admin must configure a
/// provider and its models before any conversation or model call.
pub fn ensure_provider_allowed(
	db: &Database,
	provider: &ProviderId,
	model: &AllowedModel,
) -> Result<()> {
	let settings = get_settings(db)?;

	let entry = settings
		.providers
		.iter()
		.find(|p| &p.provider == provider)
		.ok_or_else(|| Error::Chat(format!("provider `{provider}` is not configured")))?;

	if !*entry.enabled {
		return Err(Error::Chat(format!("provider `{provider}` is disabled")));
	}

	if entry.models.is_empty() {
		return Err(Error::Chat(format!("provider `{provider}` allows no models")));
	}

	if !entry.models.iter().any(|allowed| allowed == model) {
		return Err(Error::Chat(format!(
			"model `{model}` is not allowed for provider `{provider}`"
		)));
	}

	Ok(())
}

/// Validates the settings document before it is stored: an enabled provider
/// must allow at least one model, every task/default model reference must be
/// one of that provider's allowed models, and the instance default model must
/// point at an enabled provider's allowed model. A reference the runtime would
/// refuse to use must not be saveable.
fn validate_settings(settings: &InstanceSettings) -> Result<()> {
	if let Some(web_search) = &settings.web_search {
		// The provider id must name a registered search provider. The
		// settings type cannot know the set, so the membership check lives
		// here at the save path — an unknown id never reaches storage.
		if !RegisteredSearchProvider::known_id(&web_search.provider) {
			return Err(Error::Chat(format!(
				"unknown search provider `{}`",
				web_search.provider.as_str()
			)));
		}
	}

	for entry in settings.providers.iter() {
		if *entry.enabled && entry.models.is_empty() {
			return Err(Error::Chat(format!(
				"provider `{}` is enabled but allows no models",
				entry.provider
			)));
		}
		if let Some(task) = &entry.task_model
			&& !entry.models.iter().any(|allowed| allowed == task)
		{
			return Err(Error::Chat(format!(
				"task model `{task}` is not allowed for provider `{}`",
				entry.provider
			)));
		}
		if let Some(default) = &entry.default_model
			&& !entry.models.iter().any(|allowed| allowed == default)
		{
			return Err(Error::Chat(format!(
				"default model `{default}` is not allowed for provider `{}`",
				entry.provider
			)));
		}
	}

	if let Some(default) = &settings.default_model {
		let entry = settings.providers.iter().find(|p| p.provider == default.provider).ok_or_else(
			|| {
				Error::Chat(format!(
					"default model provider `{}` is not configured",
					default.provider
				))
			},
		)?;
		if !*entry.enabled {
			return Err(Error::Chat(format!(
				"default model provider `{}` is disabled",
				default.provider
			)));
		}
		if !entry.models.iter().any(|allowed| allowed == &default.model) {
			return Err(Error::Chat(format!(
				"default model `{}` is not allowed for provider `{}`",
				default.model, default.provider
			)));
		}
	}

	Ok(())
}

/// Full replace of the instance settings document, stored as one JSON blob
/// (removed when empty). Admin-only: the router gates the PUT.
pub fn update_settings(db: &Database, settings: &InstanceSettings) -> Result<()> {
	validate_settings(settings)?;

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

/// Loads the task model configured for `provider`, if any. Compaction, chat
/// titles and instruction gathering read this so a conversation on one
/// provider gets its tasks run by that provider's own cheap model.
pub fn load_task_model(db: &Database, provider: &ProviderId) -> Result<Option<AllowedModel>> {
	let settings = get_settings(db)?;
	Ok(settings
		.providers
		.iter()
		.find(|p| &p.provider == provider)
		.and_then(|p| p.task_model.clone()))
}

/// The provider and model a background task run uses (compaction, chat
/// titles, instruction gathering), resolved before the run is built. The
/// user's "run tasks locally" choice wins: always the local provider and its
/// configured task model, with no fallback to a paid provider — an
/// unconfigured local setup is an error, not a silent charge. Otherwise the
/// given provider: its task model, else `fallback` (usually the
/// conversation's own model).
pub fn resolve_task_model(
	db: &Database,
	user_id: UserId,
	provider: &ProviderId,
	fallback: AllowedModel,
) -> Result<(ProviderId, AllowedModel)> {
	let resolved = if user_settings_core::local_tasks(db, user_id)?.on() {
		let local = ProviderId::try_new(LOCAL_PROVIDER_ID)?;
		let model = load_task_model(db, &local)?.ok_or_else(|| {
			Error::Chat(
				"local tasks are on, but the local provider has no task model; pick one in the admin settings"
					.to_string(),
			)
		})?;
		(local, model)
	} else {
		(provider.clone(), load_task_model(db, provider)?.unwrap_or(fallback))
	};
	ensure_provider_allowed(db, &resolved.0, &resolved.1)?;
	Ok(resolved)
}

/// The enabled search provider, if the admin turned web search on. Chat
/// builds the `web_search`/`web_fetch` tools from this plus the user's
/// stored key; `None` means the tools are absent.
pub fn load_web_search(db: &Database) -> Result<Option<ProviderId>> {
	let settings = get_settings(db)?;
	Ok(settings.web_search.filter(|web| *web.enabled).map(|web| web.provider))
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

#[cfg(test)]
#[path = "instance_settings.test.rs"]
mod tests;
