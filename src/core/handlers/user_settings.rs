use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		user_settings::{UserSettingRecord, UserSettings},
	},
	repository::{Database, DbValue, schemas},
};

/// The single `user_kv` row holding the user's settings JSON.
const SETTINGS_KEY: &str = "settings";

/// The languages the interface ships with. The set is static: adding a
/// language means writing the translations (frontend/src/i18n/lang/*.json)
/// and extending this list.
const SUPPORTED_LANGUAGES: &[&str] = &["en", "id", "nl"];

/// Upper bound for the stored system instruction: it is injected into every
/// chat's system prompt, so one account cannot flood its own context (the
/// `apply` route and the settings PUT both go through this).
pub const INSTRUCTION_MAX_CHARS: usize = 8000;

/// Parses a stored per-user settings document. Only reached with a value this
/// server wrote, so a parse failure means corrupted stored data.
fn parse_user_settings(json: &str) -> Result<UserSettings> {
	serde_json::from_str(json).map_err(|e| Error::Database(format!("invalid stored settings: {e}")))
}

/// The account's own settings document; the default when nothing is stored.
pub fn get_user_settings(db: &Database, user_id: UserId) -> Result<UserSettings> {
	let record: Option<UserSettingRecord> = db.get_record(
		schemas::USER_KV_FIND,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(SETTINGS_KEY.to_string())],
	)?;

	match record {
		Some(row) => parse_user_settings(&row.value),
		None => Ok(UserSettings::default()),
	}
}

/// Replaces the account's settings document. Full replace, mirroring the
/// instance settings PUT, so new settings are additive fields of the JSON
/// blob; an all-default document is removed instead of stored.
pub fn update_user_settings(db: &Database, user_id: UserId, settings: &UserSettings) -> Result<()> {
	if settings
		.system_instruction
		.as_deref()
		.is_some_and(|instruction| instruction.trim().chars().count() > INSTRUCTION_MAX_CHARS)
	{
		return Err(Error::Chat(format!(
			"instruction must not exceed {INSTRUCTION_MAX_CHARS} characters"
		)));
	}

	// A stored language code, when set, must be one the interface ships with.
	if let Some(language) = settings
		.language
		.as_deref()
		.map(str::trim)
		.filter(|language| !language.is_empty())
		.filter(|language| !SUPPORTED_LANGUAGES.contains(language))
	{
		return Err(Error::Chat(format!("language '{language}' is not supported")));
	}

	if settings.is_empty() {
		db.execute(
			schemas::USER_KV_DELETE,
			vec![DbValue::Text(user_id.to_string()), DbValue::Text(SETTINGS_KEY.to_string())],
		)?;
		return Ok(());
	}

	let json = serde_json::to_string(settings)
		.map_err(|e| Error::Database(format!("serialize settings: {e}")))?;
	db.execute(
		schemas::USER_KV_UPSERT,
		vec![
			DbValue::Text(user_id.to_string()),
			DbValue::Text(SETTINGS_KEY.to_string()),
			DbValue::Text(json),
		],
	)?;
	Ok(())
}

#[cfg(test)]
#[path = "user_settings.test.rs"]
mod tests;
