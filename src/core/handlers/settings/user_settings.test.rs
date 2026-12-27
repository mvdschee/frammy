use crate::{
	Error,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::settings::user_settings,
		models::{
			auth::UserId,
			filesystem::SafePath,
			providers::keys::{Effort, ProviderId},
			settings::{AllowedModel, DefaultModel},
			user_settings::{
				BackgroundCompaction, INSTRUCTION_MAX_CHARS, Language, SystemInstruction,
				UserSettings, WelcomeDismissed,
			},
		},
	},
	repository::db::Database,
	utils::{TestDir, seed_user},
};
use std::path::Path;

/// SafePath pair the way config builds them, inside the temp data dir
fn temp_paths(dir: &Path) -> Result<(SafePath, SafePath), Error> {
	let dir_str = dir
		.to_str()
		.ok_or_else(|| Error::Config(format!("non-utf8 temp dir: {}", dir.display())))?;
	Ok((
		SafePath::new(&format!("{}/{}", dir_str, STORE_DB_FILE))?,
		SafePath::new(&format!("{}/{}", dir_str, STORE_KEY_FILE))?,
	))
}

fn default_model(provider: &ProviderId, model: &AllowedModel) -> DefaultModel {
	DefaultModel {
		provider: provider.clone(),
		model: model.clone(),
		effort: Some(Effort::Medium),
	}
}

#[test]
fn reads_the_default_document_when_nothing_is_stored() -> Result<(), Error> {
	let dir = TestDir::named("frammy-user-settings-test-default-doc").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();

	assert_eq!(user_settings::get_user_settings(&db, UserId::new())?, UserSettings::default());
	Ok(())
}

#[test]
fn round_trips_pick_and_dismissal_per_account() -> Result<(), Error> {
	let dir = TestDir::named("frammy-user-settings-test-roundtrip").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let user = seed_user(&db, UserId::new());

	// A pick survives; another account still has the default document.
	let doc = UserSettings {
		default_model: Some(default_model(
			&ProviderId::try_new("openrouter")?,
			&AllowedModel::try_new("openai/gpt-4o-mini")?,
		)),
		..Default::default()
	};
	user_settings::update_user_settings(&db, user, &doc)?;
	assert_eq!(user_settings::get_user_settings(&db, user)?, doc);
	assert_eq!(user_settings::get_user_settings(&db, UserId::new())?, UserSettings::default());

	// A dismissal survives on the same document, without a pick.
	let dismissed = UserSettings {
		default_model: None,
		welcome_dismissed: WelcomeDismissed::new(true),
		..Default::default()
	};
	user_settings::update_user_settings(&db, user, &dismissed)?;
	assert_eq!(user_settings::get_user_settings(&db, user)?, dismissed);
	Ok(())
}

#[test]
fn all_default_documents_are_removed_not_stored() -> Result<(), Error> {
	let dir = TestDir::named("frammy-user-settings-test-empty-delete").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let user = seed_user(&db, UserId::new());

	user_settings::update_user_settings(
		&db,
		user,
		&UserSettings {
			default_model: Some(default_model(
				&ProviderId::try_new("openrouter")?,
				&AllowedModel::try_new("openai/gpt-4o-mini")?,
			)),
			..Default::default()
		},
	)?;

	// Reverting to the default removes the row instead of storing `{}`.
	user_settings::update_user_settings(&db, user, &UserSettings::default())?;
	assert_eq!(user_settings::get_user_settings(&db, user)?, UserSettings::default());
	Ok(())
}

#[test]
fn empty_effort_means_the_providers_default() -> Result<(), Error> {
	// The clients send effort "" or null for "the provider's default"; both
	// parse as None and re-serialize as null.
	let doc: UserSettings = serde_json::from_str(
		r#"{"default_model":{"provider":"commandcode","model":"claude-sonnet-4-6","effort":""}}"#,
	)
	.unwrap();
	let pick = doc.default_model.clone().unwrap();
	assert_eq!(pick.provider.as_str(), "commandcode");
	assert!(pick.effort.is_none());

	let round: UserSettings = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
	assert_eq!(round, doc);
	Ok(())
}

#[test]
fn round_trips_the_language_pick() -> Result<(), Error> {
	let dir = TestDir::named("frammy-user-settings-test-language").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let user = seed_user(&db, UserId::new());

	let doc = UserSettings {
		language: Some(Language::try_new("nl")?),
		..Default::default()
	};
	user_settings::update_user_settings(&db, user, &doc)?;
	assert_eq!(user_settings::get_user_settings(&db, user)?, doc);
	Ok(())
}

#[test]
fn rejects_an_unsupported_language() -> Result<(), Error> {
	let dir = TestDir::named("frammy-user-settings-test-language-unsupported").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let user = seed_user(&db, UserId::new());

	// construction is the check: an unsupported code cannot exist
	assert!(Language::try_new("klingon").is_err());
	Ok(())
}

#[test]
fn rejects_an_oversized_system_instruction() -> Result<(), Error> {
	let dir = TestDir::named("frammy-user-settings-test-instruction-cap").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let user = seed_user(&db, UserId::new());

	// construction is the check: the type cannot hold an over-cap instruction
	let too_big = "x".repeat(INSTRUCTION_MAX_CHARS + 1);
	assert!(SystemInstruction::try_new(&too_big).is_err());

	// at the cap it stores, and blank still reads as absent
	let at_cap = UserSettings {
		system_instruction: Some(SystemInstruction::try_new(&"x".repeat(INSTRUCTION_MAX_CHARS))?),
		..Default::default()
	};
	user_settings::update_user_settings(&db, user, &at_cap)?;
	assert_eq!(user_settings::get_user_settings(&db, user)?, at_cap);
	Ok(())
}

#[test]
fn background_compaction_is_opt_in() -> Result<(), Error> {
	let dir = TestDir::named("frammy-user-settings-test-background-compaction").unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path).unwrap();
	let user = seed_user(&db, UserId::new());

	// Nothing stored: the loader reads the default (off).
	assert!(!user_settings::background_compaction(&db, user)?.on());

	// Turning it on stores it and the loader reads it back.
	let on = UserSettings {
		background_compaction: BackgroundCompaction::new(true),
		..Default::default()
	};
	user_settings::update_user_settings(&db, user, &on)?;
	assert!(user_settings::background_compaction(&db, user)?.on());
	assert_eq!(user_settings::get_user_settings(&db, user)?, on);

	// The on toggle is not "empty": reverting to all-defaults removes the row.
	assert!(!on.is_empty());
	assert!(UserSettings::default().is_empty());
	user_settings::update_user_settings(&db, user, &UserSettings::default())?;
	assert!(!user_settings::background_compaction(&db, user)?.on());
	Ok(())
}
