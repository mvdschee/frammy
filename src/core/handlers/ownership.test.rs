//! Cross-user denial matrix: every core entry point that takes a resource id
//! rejects another account's id as not found (or counts zero for bulk
//! operations) before touching the row or the filesystem, and the owner's
//! data stays intact after the failed attempts.

use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			artifact::artifacts::{
				adopt_chat_title, artifact_dir, create_artifact, delete_artifact, get_artifact,
				list_artifacts, load_preview_file, mint_preview_token, update_artifact,
			},
			chat::{
				attachments::{finalize_pending, load_attachment, upload_attachment},
				compaction::{
					compact_conversation_now, conversation_compaction_status, recent_compactions,
				},
				conversations::{
					SendEnv, create_conversation, delete_conversation, delete_conversations_bulk,
					get_messages, list_conversations, list_trashed, load_workspace_file,
					restore_conversations_bulk, send_message, update_conversation, workspace_dir,
				},
				cross_chat::{read_conversation, search_conversations},
				groups::{create_group, delete_group, list_groups, update_group},
				stream_hub::StreamRegistry,
			},
			project::projects::{
				create_project, delete_project, get_project, list_project_files, list_projects,
				load_project_file, update_project, upload_project_file,
			},
		},
		models::{
			artifact::artifacts::{
				ArtifactId, ArtifactKind, ArtifactTitle, CreateArtifactPayload,
				UpdateArtifactPayload,
			},
			auth::{Caller, Email, JwtSecret, UserId},
			chat::{
				conversations::{
					ChatMessageId, Container, CreateConversationPayload, SendMessagePayload, Title,
					UpdateConversationPayload,
				},
				groups::{CreateGroupPayload, GroupName, UpdateGroupPayload},
				search::{ArtifactOnly, ChatReadLimit, ChatSearchQuery},
			},
			config::DataDir,
			filesystem::{SafePath, UploadFileName},
			project::projects::{
				CreateProjectPayload, ProjectFileName, ProjectTitle, UpdateProjectPayload,
			},
			providers::keys::ProviderId,
			settings::AllowedModel,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas::{ATTACHMENTS_INSERT, COMPACTIONS_INSERT, MESSAGES_INSERT},
	},
	utils::{TestDir, seed_openrouter_settings, seed_user, write_test_file},
};
use std::{path::Path, sync::Arc};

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

fn create_group_payload(name: &str) -> Result<CreateGroupPayload> {
	Ok(CreateGroupPayload {
		name: GroupName::try_new(name)?,
	})
}

fn create_project_payload(title: &str) -> Result<CreateProjectPayload> {
	Ok(CreateProjectPayload {
		title: ProjectTitle::try_new(title)?,
		description: None,
		instruction: None,
	})
}

fn create_artifact_payload(title: &str) -> Result<CreateArtifactPayload> {
	Ok(CreateArtifactPayload {
		title: ArtifactTitle::try_new(title)?,
		kind: ArtifactKind::Design,
	})
}

fn chat_payload(
	artifact_id: Option<ArtifactId>,
	container: Option<Container>,
) -> Result<CreateConversationPayload> {
	Ok(CreateConversationPayload {
		title: None,
		provider: ProviderId::try_new("openrouter")?,
		model: AllowedModel::try_new("openai/gpt-4o-mini")?,
		effort: None,
		artifact_id,
		container,
	})
}

fn empty_update() -> UpdateConversationPayload {
	UpdateConversationPayload {
		title: None,
		provider: None,
		model: None,
		effort: None,
		artifact_id: None,
		container: None,
	}
}

fn seed_message_row(
	db: &Database,
	owner: UserId,
	conversation_id: crate::core::models::chat::conversations::ConversationId,
	role: &str,
	content: &str,
	created_at: &str,
) -> Result<ChatMessageId> {
	let id = ChatMessageId::new();
	db.execute(
		MESSAGES_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text(role.to_string()),
			DbValue::Text(content.to_string()),
			DbValue::Text(String::new()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(created_at.to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(owner.to_string()),
		],
	)?;
	Ok(id)
}

fn seed_compaction_row(
	db: &Database,
	owner: UserId,
	conversation_id: crate::core::models::chat::conversations::ConversationId,
) -> Result<()> {
	db.execute(
		COMPACTIONS_INSERT,
		vec![
			DbValue::Text(uuid::Uuid::new_v4().to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text("GOAL: the owner".to_string()),
			DbValue::Text("[]".to_string()),
			DbValue::Integer(100),
			DbValue::Integer(40),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Text("2026-06-01T00:00:00+00:00".to_string()),
			DbValue::Text(owner.to_string()),
		],
	)?;
	Ok(())
}

fn caller(user: UserId) -> Result<Caller> {
	let email: Email = format!("user-{user}@example.com").parse()?;
	Ok(Caller {
		id: user,
		email,
	})
}

#[tokio::test]
async fn foreign_accounts_are_denied_and_leave_owner_data_intact() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-ownership-test-denial")?;
	let db = Arc::new(db);
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());

	let group = create_group(&db, owner, create_group_payload("Owner group")?)?;
	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_project_payload("Owner project")?,
	)?;
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_artifact_payload("Owner artifact")?,
	)?;
	let artifact_folder = artifact_dir(&data_dir, owner, artifact.id)?;
	write_test_file(artifact_folder.as_ref().as_str(), "index.html", b"<h1>owner</h1>")?;
	upload_project_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		project.id,
		ProjectFileName::try_new("notes.txt")?,
		b"owner",
	)?;

	let conversation = create_conversation(&db, owner, chat_payload(None, None)?)?;
	let message_id = seed_message_row(
		&db,
		owner,
		conversation.id,
		"user",
		"hello",
		"2026-06-01T00:00:00+00:00",
	)?;
	seed_message_row(
		&db,
		owner,
		conversation.id,
		"assistant",
		"owner reply",
		"2026-06-01T00:01:00+00:00",
	)?;
	seed_compaction_row(&db, owner, conversation.id)?;
	let workspace = workspace_dir(&data_dir, owner, conversation.id)?;
	write_test_file(workspace.as_ref().as_str(), "notes.txt", b"owner")?;

	let upload_name = UploadFileName::try_new("notes.md")?;
	let saved = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		conversation.id,
		Some(upload_name.clone()),
		b"hello".to_vec(),
	)
	.await?;
	let (size, media_type) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		conversation.id,
		saved.id,
		Some(&upload_name),
	)?;
	db.execute(
		ATTACHMENTS_INSERT,
		vec![
			DbValue::Text(message_id.to_string()),
			DbValue::Text(saved.id.to_string()),
			DbValue::Text(owner.to_string()),
			DbValue::Text(conversation.id.to_string()),
			DbValue::Integer(size.value() as i64),
			DbValue::Text("2026-06-01T00:01:00+00:00".to_string()),
			DbValue::Text(media_type.as_str().to_string()),
			DbValue::Text("notes.md".to_string()),
		],
	)?;

	// Every conversation entry point denies the other account.
	assert!(matches!(get_messages(&db, other, conversation.id), Err(Error::NotFound(_))));
	assert!(matches!(
		update_conversation(&db, other, conversation.id, empty_update()),
		Err(Error::NotFound(_))
	));
	assert!(matches!(delete_conversation(&db, other, conversation.id), Err(Error::NotFound(_))));
	assert_eq!(delete_conversations_bulk(&db, other, &[conversation.id])?, 0);
	assert_eq!(restore_conversations_bulk(&db, other, &[conversation.id])?, 0);
	assert!(list_conversations(&db, other)?.is_empty());
	assert!(list_trashed(&db, other)?.is_empty());
	assert!(matches!(
		conversation_compaction_status(&db, other, conversation.id),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		compact_conversation_now(Arc::clone(&db), None, other, conversation.id).await,
		Err(Error::NotFound(_))
	));
	assert!(recent_compactions(&db, other)?.is_empty());
	assert!(matches!(
		load_workspace_file(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			other,
			conversation.id,
			"notes.txt"
		),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		send_message(
			SendEnv {
				db: Arc::clone(&db),
				data_dir: data_dir.clone(),
				limits: crate::core::models::config::StorageLimits::defaults(),
				local_models_url: None,
			},
			caller(other)?,
			conversation.id,
			SendMessagePayload::try_new("steal".to_string(), None)?,
			&StreamRegistry::default(),
		)
		.await,
		Err(Error::NotFound(_))
	));
	let query = ChatSearchQuery::try_new("owner")?;
	assert!(
		search_conversations(&db, other, None, None, None, &query, ArtifactOnly::new(false))?
			.is_empty()
	);
	assert!(matches!(
		read_conversation(&db, other, conversation.id, ChatReadLimit::try_new(5)?),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		load_attachment(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			other,
			saved.id
		),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		upload_attachment(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			other,
			conversation.id,
			Some(upload_name.clone()),
			b"steal".to_vec(),
		)
		.await,
		Err(Error::NotFound(_))
	));

	// Groups, projects, artifacts and previews deny the other account too.
	assert!(list_groups(&db, other)?.is_empty());
	assert!(matches!(
		update_group(
			&db,
			other,
			group.id,
			UpdateGroupPayload {
				name: GroupName::try_new("Stolen")?,
			},
		),
		Err(Error::NotFound(_))
	));
	assert!(matches!(delete_group(&db, other, group.id), Err(Error::NotFound(_))));

	assert!(list_projects(&db, other)?.is_empty());
	assert!(matches!(get_project(&db, other, project.id), Err(Error::NotFound(_))));
	assert!(matches!(
		update_project(
			&db,
			other,
			project.id,
			UpdateProjectPayload {
				title: Some(ProjectTitle::try_new("Stolen")?),
				description: None,
				instruction: None,
			},
		),
		Err(Error::NotFound(_))
	));
	assert!(matches!(delete_project(&db, other, project.id), Err(Error::NotFound(_))));
	assert!(matches!(
		list_project_files(&db, &data_dir, other, project.id),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		upload_project_file(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			other,
			project.id,
			ProjectFileName::try_new("stolen.txt")?,
			b"steal",
		),
		Err(Error::NotFound(_))
	));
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

	assert!(list_artifacts(&db, other)?.is_empty());
	assert!(matches!(get_artifact(&db, other, artifact.id), Err(Error::NotFound(_))));
	assert!(matches!(
		update_artifact(
			&db,
			other,
			artifact.id,
			UpdateArtifactPayload {
				title: ArtifactTitle::try_new("Stolen")?,
			},
		),
		Err(Error::NotFound(_))
	));
	assert!(matches!(delete_artifact(&db, other, artifact.id), Err(Error::NotFound(_))));
	assert!(matches!(
		adopt_chat_title(&db, other, artifact.id, conversation.id, &Title::try_new("Stolen")?),
		Err(Error::NotFound(_))
	));
	let secret = JwtSecret::try_new("p".repeat(64))?;
	assert!(matches!(
		mint_preview_token(&db, other, artifact.id, &secret),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		load_preview_file(&db, &data_dir, other, artifact.id, "index.html"),
		Err(Error::NotFound(_))
	));

	// The owner's data is untouched by every failed foreign call.
	assert_eq!(get_messages(&db, owner, conversation.id)?.len(), 2);
	assert!(read_conversation(&db, owner, conversation.id, ChatReadLimit::try_new(5)?).is_ok());
	assert_eq!(
		search_conversations(&db, owner, None, None, None, &query, ArtifactOnly::new(false))?.len(),
		1
	);
	assert!(
		load_attachment(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			owner,
			saved.id
		)
		.is_ok()
	);
	assert_eq!(get_artifact(&db, owner, artifact.id)?.title.to_string(), "Owner artifact");
	assert_eq!(list_groups(&db, owner)?.len(), 1);
	assert_eq!(list_projects(&db, owner)?.len(), 1);
	assert_eq!(list_project_files(&db, &data_dir, owner, project.id)?.len(), 1);
	assert!(Path::new(artifact_folder.as_ref().as_str()).join("index.html").exists());
	assert!(
		load_workspace_file(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			owner,
			conversation.id,
			"notes.txt"
		)
		.is_ok()
	);
	Ok(())
}

#[test]
fn foreign_ids_cannot_be_linked_into_a_chat() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-ownership-test-link")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let group = create_group(&db, owner, create_group_payload("Owner group")?)?;
	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_project_payload("Owner project")?,
	)?;
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_artifact_payload("Owner artifact")?,
	)?;

	// Another account cannot create a chat linked to the owner's resources.
	for payload in [
		chat_payload(Some(artifact.id), None)?,
		chat_payload(None, Some(Container::Group(group.id)))?,
		chat_payload(None, Some(Container::Project(project.id)))?,
	] {
		assert!(matches!(create_conversation(&db, other, payload), Err(Error::NotFound(_))));
	}

	let mine = create_conversation(&db, other, chat_payload(None, None)?)?;
	let mut update = empty_update();
	update.artifact_id = Some(Some(artifact.id));
	assert!(matches!(update_conversation(&db, other, mine.id, update), Err(Error::NotFound(_))));
	for container in [Container::Group(group.id), Container::Project(project.id)] {
		let mut update = empty_update();
		update.container = Some(container);
		assert!(matches!(
			update_conversation(&db, other, mine.id, update),
			Err(Error::NotFound(_))
		));
	}

	// The other account's chat stays unfiled and unlinked; the owner's
	// resources are untouched.
	let conversations = list_conversations(&db, other)?;
	assert_eq!(conversations.len(), 1);
	assert_eq!(conversations[0].id, mine.id);
	assert_eq!(conversations[0].artifact_id, None);
	assert_eq!(conversations[0].container, Container::Unfiled);
	assert_eq!(list_groups(&db, owner)?.len(), 1);
	assert_eq!(list_projects(&db, owner)?.len(), 1);
	assert_eq!(list_artifacts(&db, owner)?.len(), 1);
	Ok(())
}
