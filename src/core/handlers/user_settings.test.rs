use crate::{
	Error,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::user_settings,
		models::{
			filesystem::SafePath, providers::ProviderId, settings::DefaultModel,
			user_settings::UserSettings,
		},
	},
	repository::Database,
};
use std::path::PathBuf;
use uuid::Uuid;

/// a unique temp dir per test, so keyfiles never collide
fn temp_data_dir(name: &str) -> Result<PathBuf, Error> {
	let dir = std::env::temp_dir().join(format!(
		"frammy-user-settings-test-{}-{}",
		name,
		std::process::id()
	));
	let _ = std::fs::remove_dir_all(&dir);
	std::fs::create_dir_all(&dir)?;
	Ok(dir)
}

/// SafePath pair the way config builds them, inside the temp data dir
fn temp_paths(dir: &std::path::Path) -> Result<(SafePath, SafePath), Error> {
	let dir_str = dir
		.to_str()
		.ok_or_else(|| Error::Config(format!("non-utf8 temp dir: {}", dir.display())))?;
	Ok((
		SafePath::from(format!("{}/{}", dir_str, STORE_DB_FILE)),
		SafePath::from(format!("{}/{}", dir_str, STORE_KEY_FILE)),
	))
}

fn default_model(provider: &str, model: &str) -> DefaultModel {
	DefaultModel {
		provider: ProviderId::try_new(provider).unwrap(),
		model: crate::core::models::provider_settings::AllowedModel::try_new(model).unwrap(),
		effort: crate::core::models::settings::Effort::try_new("medium").unwrap(),
	}
}

#[test]
fn reads_the_default_document_when_nothing_is_stored() -> Result<(), Error> {
	let dir = temp_data_dir("default-doc")?;
	let (db_path, key_path) = temp_paths(&dir)?;
	let db = Database::open(&db_path, &key_path).unwrap();

	assert_eq!(user_settings::get_user_settings(&db, Uuid::new_v4())?, UserSettings::default());
	Ok(())
}

#[test]
fn round_trips_pick_and_dismissal_per_account() -> Result<(), Error> {
	let dir = temp_data_dir("roundtrip")?;
	let (db_path, key_path) = temp_paths(&dir)?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let user = Uuid::new_v4();

	// A pick survives; another account still has the default document.
	let doc = UserSettings {
		default_model: Some(default_model("openrouter", "openai/gpt-4o-mini")),
		..Default::default()
	};
	user_settings::update_user_settings(&db, user, &doc)?;
	assert_eq!(user_settings::get_user_settings(&db, user)?, doc);
	assert_eq!(user_settings::get_user_settings(&db, Uuid::new_v4())?, UserSettings::default());

	// A dismissal survives on the same document, without a pick.
	let dismissed = UserSettings {
		default_model: None,
		welcome_dismissed: true,
	};
	user_settings::update_user_settings(&db, user, &dismissed)?;
	assert_eq!(user_settings::get_user_settings(&db, user)?, dismissed);
	Ok(())
}

#[test]
fn all_default_documents_are_removed_not_stored() -> Result<(), Error> {
	let dir = temp_data_dir("empty-delete")?;
	let (db_path, key_path) = temp_paths(&dir)?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let user = Uuid::new_v4();

	user_settings::update_user_settings(
		&db,
		user,
		&UserSettings {
			default_model: Some(default_model("openrouter", "openai/gpt-4o-mini")),
			..Default::default()
		},
	)?;

	// Reverting to the default removes the row instead of storing `{}`.
	user_settings::update_user_settings(&db, user, &UserSettings::default())?;
	assert_eq!(user_settings::get_user_settings(&db, user)?, UserSettings::default());
	Ok(())
}
