use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		user_settings::{
			BackgroundCompaction, BackgroundMemories, LocalTasks, UserSettingRecord, UserSettings,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas::{USER_KV_DELETE, USER_KV_FIND, USER_KV_UPSERT},
	},
	utils::json_error_location,
};

/// The single `user_kv` row holding the user's settings JSON.
const SETTINGS_KEY: &str = "settings";

/// Parses a stored per-user settings document. Only reached with a value this
/// server wrote, so a parse failure means corrupted stored data.
fn parse_user_settings(json: &str) -> Result<UserSettings> {
	serde_json::from_str(json).map_err(|e| {
		Error::Database(format!("invalid stored settings at {}", json_error_location(&e)))
	})
}

/// The account's own settings document; the default when nothing is stored.
pub fn get_user_settings(db: &Database, user_id: UserId) -> Result<UserSettings> {
	let record: Option<UserSettingRecord> = db.get_record(
		USER_KV_FIND,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(SETTINGS_KEY.to_string())],
	)?;

	match record {
		Some(row) => parse_user_settings(&row.value),
		None => Ok(UserSettings::default()),
	}
}

/// The account's background compaction choice: the stored flag, or off when
/// nothing is stored (allowing background compacting is opt-in).
pub fn background_compaction(db: &Database, user_id: UserId) -> Result<BackgroundCompaction> {
	Ok(get_user_settings(db, user_id)?.background_compaction)
}

/// The account's run-tasks-locally choice: the stored flag, or off when
/// nothing is stored (running the background tasks on the local model is
/// opt-in).
pub fn local_tasks(db: &Database, user_id: UserId) -> Result<LocalTasks> {
	Ok(get_user_settings(db, user_id)?.local_tasks)
}

/// The account's background-memory choice: the stored flag, or off when
/// nothing is stored (background memory extraction is opt-in).
pub fn background_memories(db: &Database, user_id: UserId) -> Result<BackgroundMemories> {
	Ok(get_user_settings(db, user_id)?.background_memories)
}

/// Replaces the account's settings document. Full replace, mirroring the
/// instance settings PUT, so new settings are additive fields of the JSON
/// blob; an all-default document is removed instead of stored. Field rules
/// (instruction cap, shipped languages) live in the model types, which
/// validate at deserialization.
pub fn update_user_settings(db: &Database, user_id: UserId, settings: &UserSettings) -> Result<()> {
	if settings.is_empty() {
		db.execute(
			USER_KV_DELETE,
			vec![DbValue::Text(user_id.to_string()), DbValue::Text(SETTINGS_KEY.to_string())],
		)?;
		return Ok(());
	}

	let json = serde_json::to_string(settings)
		.map_err(|e| Error::Database(format!("serialize settings: {e}")))?;
	db.execute(
		USER_KV_UPSERT,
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
