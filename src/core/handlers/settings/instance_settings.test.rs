use super::{
	SETTINGS_KEY, ensure_provider_allowed, get_settings, resolve_task_model, update_settings,
};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::models::{
		auth::UserId,
		filesystem::SafePath,
		providers::keys::ProviderId,
		settings::{AllowedModel, InstanceSettings},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	utils::{TestDir, seed_user},
};
use uuid::Uuid;

fn open_db(name: &str) -> Result<(Database, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	Ok((db, dir))
}

fn provider(id: &str) -> Result<ProviderId> {
	ProviderId::try_new(id)
}

fn model(id: &str) -> Result<AllowedModel> {
	AllowedModel::try_new(id)
}

fn parse(json: &str) -> Result<InstanceSettings> {
	serde_json::from_str(json).map_err(|e| Error::Database(format!("settings json: {e}")))
}

#[test]
fn fresh_and_cleared_settings_fail_closed() -> Result<()> {
	let (db, _dir) = open_db(&format!("frammy-instance-settings-fresh-{}", Uuid::new_v4()))?;
	let openrouter = provider("openrouter")?;
	let selected = model("openai/gpt-4o-mini")?;

	// A fresh store has no provider entries: nothing is selectable.
	let err = ensure_provider_allowed(&db, &openrouter, &selected);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not configured")));

	// Clearing the document back to default also fails closed.
	update_settings(&db, &InstanceSettings::default())?;
	let err = ensure_provider_allowed(&db, &openrouter, &selected);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not configured")));

	// A disabled provider is refused even with the model listed.
	let disabled = parse(
		r#"{"providers":[{"provider":"openrouter","enabled":false,"zero_retention":true,"models":["openai/gpt-4o-mini"]}]}"#,
	)?;
	update_settings(&db, &disabled)?;
	let err = ensure_provider_allowed(&db, &openrouter, &selected);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("disabled")));

	// A saved enabled provider with its allowed model passes; another model
	// still fails.
	let enabled = parse(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["openai/gpt-4o-mini"]}]}"#,
	)?;
	update_settings(&db, &enabled)?;
	ensure_provider_allowed(&db, &openrouter, &selected)?;
	let err = ensure_provider_allowed(&db, &openrouter, &model("openai/gpt-4o")?);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not allowed")));
	Ok(())
}

#[test]
fn ensure_rejects_a_stored_enabled_provider_with_an_empty_model_list() -> Result<()> {
	let (db, _dir) = open_db(&format!("frammy-instance-settings-empty-{}", Uuid::new_v4()))?;
	// Bypass validation directly to prove the runtime check fails closed even
	// on a legacy/hand-edited blob.
	let json = r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":[]}]}"#;
	db.execute(
		schemas::INSTANCE_KV_UPSERT,
		vec![DbValue::Text(SETTINGS_KEY.to_string()), DbValue::Text(json.to_string())],
	)?;
	let err = ensure_provider_allowed(&db, &provider("openrouter")?, &model("m")?);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("allows no models")));
	Ok(())
}

#[test]
fn save_validates_enabled_models_and_model_references() -> Result<()> {
	let (db, _dir) = open_db(&format!("frammy-instance-settings-save-{}", Uuid::new_v4()))?;
	let reject = |json: &str, needle: &str| -> Result<()> {
		let settings = parse(json)?;
		match update_settings(&db, &settings) {
			Err(Error::Chat(message)) if message.contains(needle) => Ok(()),
			other => {
				Err(Error::Chat(format!("expected rejection containing `{needle}`, got {other:?}")))
			},
		}
	};

	reject(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":[]}]}"#,
		"enabled but allows no models",
	)?;
	reject(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["a"],"task_model":"b"}]}"#,
		"task model `b` is not allowed",
	)?;
	reject(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["a"],"default_model":"b"}]}"#,
		"default model `b` is not allowed",
	)?;
	reject(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["a"]}],"default_model":{"provider":"openrouter","model":"b"}}"#,
		"default model `b` is not allowed",
	)?;
	reject(
		r#"{"default_model":{"provider":"openrouter","model":"a"}}"#,
		"default model provider `openrouter` is not configured",
	)?;
	reject(
		r#"{"providers":[{"provider":"openrouter","enabled":false,"zero_retention":true,"models":["a"]}],"default_model":{"provider":"openrouter","model":"a"}}"#,
		"default model provider `openrouter` is disabled",
	)?;

	// Valid references save and read back.
	let valid = parse(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["a","b"],"task_model":"a","default_model":"b"}],"default_model":{"provider":"openrouter","model":"b"}}"#,
	)?;
	update_settings(&db, &valid)?;
	let stored = get_settings(&db)?;
	assert_eq!(stored.default_model.as_ref().map(|d| d.model.to_string()), Some("b".to_string()));
	assert_eq!(
		stored.providers.iter().next().and_then(|p| p.task_model.as_ref()).map(|m| m.to_string()),
		Some("a".to_string())
	);
	Ok(())
}

#[test]
fn background_task_model_resolution_fails_closed_on_fresh_settings() -> Result<()> {
	let (db, _dir) = open_db(&format!("frammy-instance-settings-tasks-{}", Uuid::new_v4()))?;
	let user = seed_user(&db, UserId::new());
	let conversation_provider = provider("openrouter")?;
	let fallback = model("openai/gpt-4o-mini")?;

	let err = resolve_task_model(&db, user, &conversation_provider, fallback.clone());
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not configured")));

	let enabled = parse(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["openai/gpt-4o-mini"]}]}"#,
	)?;
	update_settings(&db, &enabled)?;
	let (resolved_provider, resolved_model) =
		resolve_task_model(&db, user, &conversation_provider, fallback.clone())?;
	assert_eq!(resolved_provider, conversation_provider);
	assert_eq!(resolved_model, fallback);
	Ok(())
}
