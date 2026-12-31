use super::{
	create_project, delete_project, file_index, get_project, list_project_files, load_project_file,
	project_dir, update_project, upload_project_file,
};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{chat::conversations::list_conversations, filesystem},
		models::{
			auth::UserId,
			chat::conversations::{Container, CreateConversationPayload},
			config::DataDir,
			filesystem::SafePath,
			project::projects::{
				CreateProjectPayload, ProjectDescription, ProjectFileName, ProjectInstruction,
				ProjectTitle, UpdateProjectPayload,
			},
			providers::keys::ProviderId,
			settings::AllowedModel,
		},
	},
	repository::db::Database,
	utils::{TestDir, seed_openrouter_settings, seed_user, write_test_file},
};

fn open_store(name: &str) -> Result<(Database, DataDir, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	seed_openrouter_settings(&db)?;
	let data_dir = DataDir::try_new(&dir_str)?;
	Ok((db, data_dir, dir))
}

fn create_payload(title: &str) -> Result<CreateProjectPayload> {
	Ok(CreateProjectPayload {
		title: ProjectTitle::try_new(title)?,
		description: None,
		instruction: None,
	})
}

#[test]
fn projects_round_trip_update_and_provision_the_folder() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-projects-test-crud")?;
	let user = seed_user(&db, UserId::new());

	let created = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		CreateProjectPayload {
			title: ProjectTitle::try_new("  Voorra  ")?,
			description: Some(ProjectDescription::try_new("grocery app")?),
			instruction: Some(ProjectInstruction::try_new("use Dutch")?),
		},
	)?;
	assert_eq!(created.title.to_string(), "Voorra");
	assert_eq!(created.description.as_ref().map(|d| d.to_string()).as_deref(), Some("grocery app"));
	assert_eq!(created.instruction.as_ref().map(|i| i.to_string()).as_deref(), Some("use Dutch"));

	let folder = project_dir(&data_dir, user, created.id)?;
	assert!(std::path::Path::new(folder.as_ref().as_str()).exists());
	assert_eq!(get_project(&db, user, created.id)?.id, created.id);

	// title/description/instruction update: absent unchanged, Some(None) clears
	let updated = update_project(
		&db,
		user,
		created.id,
		UpdateProjectPayload {
			title: Some(ProjectTitle::try_new("Voorra 2")?),
			description: None,
			instruction: Some(None),
		},
	)?;
	assert_eq!(updated.title.to_string(), "Voorra 2");
	assert_eq!(updated.description.as_ref().map(|d| d.to_string()).as_deref(), Some("grocery app"));
	assert_eq!(updated.instruction, None);

	// another user's project reads as not found
	let other = seed_user(&db, UserId::new());
	assert!(matches!(get_project(&db, other, created.id), Err(Error::NotFound(_))));
	assert!(matches!(
		update_project(
			&db,
			other,
			created.id,
			UpdateProjectPayload {
				title: Some(ProjectTitle::try_new("Stolen")?),
				description: None,
				instruction: None,
			},
		),
		Err(Error::NotFound(_))
	));
	assert!(delete_project(&db, other, created.id).is_err());
	Ok(())
}

#[test]
fn deleting_a_project_unlinks_its_chats() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-projects-test-delete")?;
	let user = seed_user(&db, UserId::new());
	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Voorra")?,
	)?;

	let conversation = crate::core::handlers::chat::conversations::create_conversation(
		&db,
		user,
		CreateConversationPayload {
			title: None,
			private: None,
			provider: ProviderId::try_new("openrouter")?,
			model: AllowedModel::try_new("openai/gpt-4o-mini")?,
			effort: None,
			artifact_id: None,
			container: Some(Container::Project(project.id)),
		},
	)?;
	assert_eq!(conversation.container, Container::Project(project.id));

	delete_project(&db, user, project.id)?;
	let listed = list_conversations(&db, user)?;
	assert_eq!(listed.len(), 1);
	assert_eq!(listed[0].container, Container::Unfiled);
	assert!(matches!(get_project(&db, user, project.id), Err(Error::NotFound(_))));
	Ok(())
}

#[test]
fn project_files_list_serve_and_stay_confined() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-projects-test-files")?;
	let user = seed_user(&db, UserId::new());
	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Voorra")?,
	)?;
	let folder = project_dir(&data_dir, user, project.id)?;
	write_test_file(folder.as_ref().as_str(), "notes.txt", b"hello")?;
	write_test_file(folder.as_ref().as_str(), "assets/app.css", b"body{}")?;
	write_test_file(folder.as_ref().as_str(), ".hidden", b"skip")?;

	let entries = list_project_files(&db, &data_dir, user, project.id)?;
	let paths: Vec<_> = entries.iter().map(|e| e.path.as_str().to_string()).collect();
	assert_eq!(paths, vec!["assets/app.css", "notes.txt"]);
	assert_eq!(file_index(&data_dir, user, project.id)?, paths);

	let file = load_project_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		project.id,
		"notes.txt",
	)?;
	assert_eq!(file.bytes, b"hello");
	assert_eq!(file.filename, "notes.txt");

	// traversal, missing files and symlinks read as not found
	let escape_rel = format!("{user}/escape.txt");
	write_test_file(data_dir.as_str(), &escape_rel, b"secret")?;
	let escape_path = format!("{}/{escape_rel}", data_dir.as_str());
	std::os::unix::fs::symlink(&escape_path, format!("{}/link.txt", folder.as_ref().as_str()))?;
	for raw in ["../escape.txt", "link.txt", "assets", "missing.txt"] {
		let err = load_project_file(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			user,
			project.id,
			raw,
		);
		assert!(matches!(err, Err(Error::NotFound(_))), "{raw}");
	}

	// another user's project reads as not found
	let other = seed_user(&db, UserId::new());
	assert!(matches!(
		load_project_file(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			other,
			project.id,
			"notes.txt"
		),
		Err(Error::NotFound(_))
	));
	Ok(())
}

#[test]
fn project_files_upload_and_replace() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-projects-test-upload")?;
	let user = seed_user(&db, UserId::new());
	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Voorra")?,
	)?;

	let entry = upload_project_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		project.id,
		ProjectFileName::try_new("brief.md")?,
		b"first",
	)?;
	assert_eq!(entry.path.as_str(), "brief.md");
	assert_eq!(entry.size.value(), 5);

	upload_project_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		project.id,
		ProjectFileName::try_new("brief.md")?,
		b"second",
	)?;
	let listed = list_project_files(&db, &data_dir, user, project.id)?;
	assert_eq!(listed.len(), 1);
	assert_eq!(listed[0].size.value(), 6);

	// invalid names are rejected at construction
	for raw in ["", "  ", ".hidden", "..", "a/b.txt", "a\\b.txt", "a\nb"] {
		assert!(ProjectFileName::try_new(raw).is_err(), "{raw:?}");
	}

	// another user's project reads as not found
	let other = seed_user(&db, UserId::new());
	assert!(matches!(
		upload_project_file(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			other,
			project.id,
			ProjectFileName::try_new("other.txt")?,
			b"nope",
		),
		Err(Error::NotFound(_))
	));
	Ok(())
}
