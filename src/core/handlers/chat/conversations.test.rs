use super::{
	SendEnv, WORKSPACE_PREVIEW_TOKEN_AUDIENCE, WorkspacePreviewClaims, build_system_prompt,
	insert_message, insert_user_message_with_attachments, linked_artifacts_section,
	mint_workspace_preview_token, send_message, to_chat_message, verify_workspace_preview_session,
	verify_workspace_preview_token,
};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			artifact::artifacts::{
				PREVIEW_TOKEN_AUDIENCE, add_artifact_link, adopt_chat_title, artifact_dir,
				create_artifact, delete_artifact, get_artifact, mint_preview_token,
				update_artifact,
			},
			chat::{
				attachments,
				chat_tools::{self, ToolContext, ToolOutput},
				conversations::{
					create_conversation, delete_conversation, delete_conversations_bulk,
					get_messages, list_conversations, list_trashed, load_owned_conversation,
					load_workspace_file, restore_conversations_bulk, update_conversation,
					workspace_dir,
				},
				groups as group_handlers,
				stream_hub::StreamRegistry,
				virtual_fs::{Access, MountPoint, VirtualFs},
			},
			filesystem as fs_handlers,
			memory::memories,
			project::projects as project_handlers,
			purge::{PurgeContext, tick_at},
			settings::{instance_settings, user_settings as user_settings_core},
			storage::UserStorage,
		},
		models::{
			artifact::artifacts::{
				Artifact, ArtifactId, ArtifactKind, ArtifactTitle, CreateArtifactPayload,
				PreviewToken, UpdateArtifactPayload,
			},
			auth::{Caller, JwtId, JwtSecret, SessionVersion, UnixSeconds, UserId},
			chat::{
				conversations::{
					AttachmentId, AttachmentInput, BulkConversationPayload, ChatMessageId,
					ChatRole, Container, ConversationId, CreateConversationPayload,
					MAX_ATTACHMENTS, MAX_BULK_CONVERSATIONS, MESSAGE_MAX_CHARS, Message,
					MessageAttachment, SendMessagePayload, ServeMediaType, StoredBytes, Title,
					UpdateConversationPayload,
				},
				groups::{CreateGroupPayload, Group, GroupName},
			},
			config::DataDir,
			filesystem::{SafePath, UploadFileName},
			project::projects::{CreateProjectPayload, Project, ProjectInstruction, ProjectTitle},
			providers::keys::ProviderId,
			settings::{AllowedModel, InstanceSettings},
			user_settings::{SystemInstruction, UserSettings},
		},
		prompts,
	},
	repository::{
		db::{Database, DbValue},
		schemas::{
			ATTACHMENTS_INSERT, COMPACTIONS_INSERT, CONVERSATIONS_FIND_BY_ID, CONVERSATIONS_INSERT,
			CONVERSATIONS_SOFT_DELETE, CONVERSATIONS_TOUCH, CONVERSATIONS_UPDATE_SETTINGS,
			CONVERSATIONS_UPDATE_TITLE, MEMORY_PROGRESS_UPSERT, MESSAGES_INSERT,
		},
	},
	services::providers::{ChatContent, ChatPart, ToolCall},
	utils::{TestDir, seed_openrouter_settings, seed_user, write_test_file},
};
use chrono::Utc;
use std::{path::Path, sync::Arc};
use uuid::Uuid;

/// SafePath pair the way config builds them, inside the temp data dir.
fn temp_paths(
	dir: &Path,
) -> Result<(crate::core::models::filesystem::SafePath, crate::core::models::filesystem::SafePath)>
{
	let dir_str = dir
		.to_str()
		.ok_or_else(|| Error::Config(format!("non-utf8 temp dir: {}", dir.display())))?;
	Ok((
		crate::core::models::filesystem::SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		crate::core::models::filesystem::SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	))
}

fn open_db(name: &str) -> Result<(Database, TestDir)> {
	let dir = TestDir::named(name)?;
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path)?;
	seed_openrouter_settings(&db)?;
	Ok((db, dir))
}

fn open_empty_db(name: &str) -> Result<(Database, TestDir)> {
	let dir = TestDir::named(name)?;
	let (db_path, key_path) = temp_paths(dir.path())?;
	let db = Database::open(&db_path, &key_path)?;
	Ok((db, dir))
}

fn data_dir_for(dir: &TestDir) -> Result<DataDir> {
	DataDir::try_new(&dir.path_str())
}

fn create_design(
	db: &Database,
	data_dir: &DataDir,
	limits: &crate::core::models::config::StorageLimits,
	user: UserId,
	title: &str,
) -> Result<Artifact> {
	create_artifact(
		db,
		data_dir,
		limits,
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new(title)?,
			kind: ArtifactKind::Design,
		},
	)
}

fn create_group(db: &Database, user: UserId, name: &str) -> Result<Group> {
	group_handlers::create_group(
		db,
		user,
		CreateGroupPayload {
			name: GroupName::try_new(name)?,
		},
	)
}

fn create_project(
	db: &Database,
	data_dir: &DataDir,
	limits: &crate::core::models::config::StorageLimits,
	user: UserId,
	title: &str,
) -> Result<Project> {
	project_handlers::create_project(
		db,
		data_dir,
		limits,
		user,
		CreateProjectPayload {
			title: ProjectTitle::try_new(title)?,
			description: None,
			instruction: None,
		},
	)
}

fn create_conversation_payload(
	artifact_id: Option<ArtifactId>,
) -> Result<CreateConversationPayload> {
	Ok(CreateConversationPayload {
		title: None,
		private: None,
		provider: ProviderId::try_new("openrouter")?,
		model: AllowedModel::try_new("openai/gpt-4o-mini")?,
		effort: None,
		artifact_id,
		container: None,
	})
}

fn update_payload(artifact_id: Option<Option<ArtifactId>>) -> UpdateConversationPayload {
	UpdateConversationPayload {
		title: None,
		provider: None,
		model: None,
		effort: None,
		artifact_id,
		container: None,
	}
}

/// Seeds one live conversation row owned by `user` and returns its id.
fn seed_conversation(db: &Database, user: &UserId) -> Result<ConversationId> {
	let id = ConversationId::new();
	db.execute(
		CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text(String::new()),
			DbValue::Text("openrouter".to_string()),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Integer(0),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;
	Ok(id)
}

/// Seeds one message row on the conversation.
fn seed_message(
	db: &Database,
	user_id: &UserId,
	conversation_id: &ConversationId,
	content: &str,
) -> Result<()> {
	db.execute(
		MESSAGES_INSERT,
		vec![
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text("user".to_string()),
			DbValue::Text(content.to_string()),
			DbValue::Text(String::new()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(user_id.to_string()),
		],
	)?;
	Ok(())
}

/// True when the row still exists at all (live or soft-deleted).
fn row_exists(db: &Database, user_id: UserId, id: &ConversationId) -> Result<bool> {
	let found: Option<crate::core::models::chat::conversations::Conversation> = db.get_record(
		CONVERSATIONS_FIND_BY_ID,
		vec![DbValue::Text(id.to_string()), DbValue::Text(user_id.to_string())],
	)?;
	Ok(found.is_some())
}

#[test]
fn a_deleted_conversation_hides_and_restores_with_its_messages() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-soft-delete")?;
	let user = seed_user(&db, UserId::new());
	let id = seed_conversation(&db, &user)?;
	seed_message(&db, &user, &id, "hello")?;
	let other = seed_user(&db, UserId::new());
	let foreign = seed_conversation(&db, &other)?;

	// Delete hides it from the list and the ownership-checked read.
	delete_conversation(&db, user, id)?;
	assert!(!row_exists(&db, user, &id)?);
	assert!(list_conversations(&db, user)?.is_empty());

	// Another user's delete reads as not found and deletes nothing.
	assert!(delete_conversation(&db, user, foreign).is_err());

	// The undo restores the row; the message survived the soft delete.
	restore_conversations_bulk(&db, user, &[id])?;
	assert!(row_exists(&db, user, &id)?);
	assert_eq!(list_conversations(&db, user)?.len(), 1);
	Ok(())
}

#[test]
fn a_stale_restore_fails_instead_of_succeeding_silently() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-stale-restore")?;
	let user = seed_user(&db, UserId::new());
	let id = seed_conversation(&db, &user)?;

	// Never deleted: the restore matches nothing, so the caller sees the
	// mismatch instead of a silent success.
	assert_eq!(restore_conversations_bulk(&db, user, &[id])?, 0);
	Ok(())
}

#[tokio::test]
async fn a_purge_removes_only_expired_rows() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-purge")?;
	let data_dir = data_dir_for(&dir)?;
	let db = Arc::new(db);
	let user = seed_user(&db, UserId::new());
	let old = seed_conversation(&db, &user)?;
	seed_message(&db, &user, &old, "to be purged")?;
	let fresh = seed_conversation(&db, &user)?;

	// on-disk workspaces for both: only the expired one's goes away
	let old_workspace = workspace_dir(&data_dir, user, old)?;
	let fresh_workspace = workspace_dir(&data_dir, user, fresh)?;
	write_test_file(old_workspace.as_str(), "notes.txt", b"old")?;
	write_test_file(fresh_workspace.as_str(), "notes.txt", b"fresh")?;

	// Two deletes; the old one's timestamp is moved back past the cutoff by
	// hand (the purge only removes what was deleted before it), the fresh
	// one stays at now.
	delete_conversation(&db, user, old)?;
	delete_conversation(&db, user, fresh)?;
	db.execute(
		"UPDATE conversations SET deleted_at = ?2 WHERE id = ?1",
		vec![
			DbValue::Text(old.to_string()),
			DbValue::Text((Utc::now() - chrono::Duration::hours(48)).to_rfc3339()),
		],
	)?;
	tick_at(
		PurgeContext {
			db: Arc::clone(&db),
			data_dir: Arc::new(data_dir.clone()),
			limits: Arc::new(crate::core::models::config::StorageLimits::defaults()),
			streams: Arc::new(StreamRegistry::default()),
		},
		Utc::now(),
	)
	.await?;

	// The old set is fully gone (messages and workspace with it); the fresh
	// one survives and can still be restored.
	assert!(!row_exists(&db, user, &old)?);
	assert!(!Path::new(old_workspace.as_str()).exists());
	assert!(Path::new(fresh_workspace.as_str()).join("notes.txt").exists());
	let messages: Vec<crate::core::models::chat::conversations::Message> = db.get_records(
		"SELECT id, conversation_id, role, content, reasoning, tool_call_id, tool_calls_json, created_at, prompt_tokens, completion_tokens, cached_tokens, cost_usd FROM messages WHERE conversation_id = ?1",
		vec![DbValue::Text(old.to_string())],
	)?;
	assert!(messages.is_empty());
	assert!(restore_conversations_bulk(&db, user, &[fresh])? == 1);
	Ok(())
}

#[test]
fn configured_providers_and_models_gate_conversation_selection() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-provider-gate")?;
	let user = seed_user(&db, UserId::new());
	let settings: InstanceSettings = serde_json::from_str(
		r#"{"providers":[{"provider":"openrouter","enabled":false,"zero_retention":true,"models":["openai/gpt-4o-mini"]}]}"#,
	)
	.map_err(|e| Error::Database(format!("settings json: {e}")))?;
	instance_settings::update_settings(&db, &settings)?;

	// a disabled provider is refused at create
	let err = create_conversation(&db, user, create_conversation_payload(None)?);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("disabled")));

	// an unconfigured provider is refused too
	let mut payload = create_conversation_payload(None)?;
	payload.provider = ProviderId::try_new("local")?;
	let err = create_conversation(&db, user, payload);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not configured")));

	let enabled: InstanceSettings = serde_json::from_str(
		r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["openai/gpt-4o-mini","openai/gpt-4o"]}]}"#,
	)
	.map_err(|e| Error::Database(format!("settings json: {e}")))?;
	instance_settings::update_settings(&db, &enabled)?;

	let created = create_conversation(&db, user, create_conversation_payload(None)?)?;

	// switching to a model outside the allowlist is refused
	let mut update = update_payload(None);
	update.model = Some(AllowedModel::try_new("openai/other")?);
	let err = update_conversation(&db, user, created.id, update);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not allowed")));

	// switching to an allowed model works
	let mut update = update_payload(None);
	update.model = Some(AllowedModel::try_new("openai/gpt-4o")?);
	let moved = update_conversation(&db, user, created.id, update)?;
	assert_eq!(moved.model.as_str(), "openai/gpt-4o");
	Ok(())
}

#[test]
fn fresh_and_cleared_settings_reject_conversation_create_and_update() -> Result<()> {
	let (db, _dir) = open_empty_db("frammy-conversations-test-fail-closed")?;
	let user = seed_user(&db, UserId::new());

	// Fresh install: no provider entry, so creation fails closed.
	let err = create_conversation(&db, user, create_conversation_payload(None)?);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not configured")));

	// With configured settings the conversation exists...
	seed_openrouter_settings(&db)?;
	let created = create_conversation(&db, user, create_conversation_payload(None)?)?;

	// ... and clearing the document rejects both create and update.
	instance_settings::update_settings(&db, &InstanceSettings::default())?;
	let err = update_conversation(&db, user, created.id, update_payload(None));
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not configured")));
	let err = create_conversation(&db, user, create_conversation_payload(None)?);
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not configured")));
	Ok(())
}

#[tokio::test]
async fn send_message_fails_closed_on_cleared_settings_before_persisting() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-send-fail-closed")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_conversation(&db, user, create_conversation_payload(None)?)?;
	instance_settings::update_settings(&db, &InstanceSettings::default())?;

	let payload = SendMessagePayload::try_new("hello".to_string(), None)?;
	let caller = Caller {
		id: user,
		email: "user@example.com".parse()?,
	};
	let registry = StreamRegistry::default();
	let db = Arc::new(db);
	let err = send_message(
		SendEnv {
			db: Arc::clone(&db),
			data_dir,
			limits: crate::core::models::config::StorageLimits::defaults(),
			local_models_url: None,
		},
		caller,
		conversation.id,
		payload,
		&registry,
	)
	.await;
	assert!(matches!(err, Err(Error::Chat(message)) if message.contains("not configured")));
	assert!(get_messages(&db, user, conversation.id)?.is_empty());
	Ok(())
}

#[test]
fn a_bulk_delete_only_touches_the_callers_own_chats() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-bulk")?;
	let user = seed_user(&db, UserId::new());
	let mine = seed_conversation(&db, &user)?;
	let foreign = seed_conversation(&db, &seed_user(&db, UserId::new()))?;

	let deleted = delete_conversations_bulk(&db, user, &[mine, foreign])?;
	assert_eq!(deleted, 1);
	assert!(!row_exists(&db, user, &mine)?);
	assert!(list_conversations(&db, user)?.is_empty());

	// The undo only counts what came back; the foreign id stayed deleted.
	assert_eq!(restore_conversations_bulk(&db, user, &[mine, foreign])?, 1);
	assert!(row_exists(&db, user, &mine)?);
	Ok(())
}

#[test]
fn the_trash_list_shows_only_the_callers_deleted_chats() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-trash-list")?;
	let user = seed_user(&db, UserId::new());
	let live = seed_conversation(&db, &user)?;
	let gone = seed_conversation(&db, &user)?;
	delete_conversation(&db, user, gone)?;

	let trashed = list_trashed(&db, user)?;
	assert_eq!(trashed.len(), 1);
	assert_eq!(trashed[0].id, gone);

	// a restore takes the row out of the trash again
	restore_conversations_bulk(&db, user, &[gone])?;
	assert!(list_trashed(&db, user)?.is_empty());
	assert!(row_exists(&db, user, &live)?);

	// another account's trash stays out
	let other = seed_user(&db, UserId::new());
	let foreign = seed_conversation(&db, &other)?;
	delete_conversation(&db, other, foreign)?;
	assert!(list_trashed(&db, user)?.is_empty());
	Ok(())
}

fn parse_update(json: &str) -> Result<UpdateConversationPayload> {
	serde_json::from_str(json).map_err(|e| Error::Chat(e.to_string()))
}

#[test]
fn a_conversation_links_switches_and_clears_an_artifact() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-artifact-link")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let first = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"First",
	)?;
	let second = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Second",
	)?;

	let created = create_conversation(&db, user, create_conversation_payload(Some(first.id))?)?;
	assert_eq!(created.artifact_id, Some(first.id));
	assert_eq!(list_conversations(&db, user)?[0].artifact_id, Some(first.id));
	let json = serde_json::to_value(&created).map_err(|e| Error::Chat(e.to_string()))?;
	assert_eq!(json["artifact_id"], first.id.to_string());

	// switch to another artifact
	let switched =
		update_conversation(&db, user, created.id, update_payload(Some(Some(second.id))))?;
	assert_eq!(switched.artifact_id, Some(second.id));

	// an absent field leaves the link unchanged
	let untouched =
		update_conversation(&db, user, created.id, parse_update(r#"{"title":"kept"}"#)?)?;
	assert_eq!(untouched.artifact_id, Some(second.id));

	// sending null clears it — the wire shape serde alone would conflate with
	// an absent field
	let cleared =
		update_conversation(&db, user, created.id, parse_update(r#"{"artifact_id":null}"#)?)?;
	assert_eq!(cleared.artifact_id, None);
	assert_eq!(list_conversations(&db, user)?[0].artifact_id, None);

	// re-link and clear with an empty string too
	update_conversation(&db, user, created.id, update_payload(Some(Some(first.id))))?;
	let cleared =
		update_conversation(&db, user, created.id, parse_update(r#"{"artifact_id":""}"#)?)?;
	assert_eq!(cleared.artifact_id, None);
	Ok(())
}

#[test]
fn the_first_linked_chat_names_the_artifact() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-artifact-title")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Untitled design",
	)?;
	let first = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;
	let second = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;

	adopt_chat_title(&db, user, artifact.id, first.id, &Title::try_new("Coffee shop")?)?;
	assert_eq!(get_artifact(&db, user, artifact.id)?.title, ArtifactTitle::try_new("Coffee shop")?);

	// a later chat's title leaves the design name alone
	adopt_chat_title(&db, user, artifact.id, second.id, &Title::try_new("Menu tweak")?)?;
	assert_eq!(get_artifact(&db, user, artifact.id)?.title, ArtifactTitle::try_new("Coffee shop")?);

	// a manually renamed design is never overwritten
	let renamed = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Untitled design",
	)?;
	let chat = create_conversation(&db, user, create_conversation_payload(Some(renamed.id))?)?;
	update_artifact(
		&db,
		user,
		renamed.id,
		UpdateArtifactPayload {
			title: ArtifactTitle::try_new("My brand")?,
		},
	)?;
	adopt_chat_title(&db, user, renamed.id, chat.id, &Title::try_new("Other")?)?;
	assert_eq!(get_artifact(&db, user, renamed.id)?.title, ArtifactTitle::try_new("My brand")?);
	Ok(())
}

#[test]
fn another_users_artifact_cannot_be_linked() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-artifact-foreign")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let mine = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Mine",
	)?;
	let foreign = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		other,
		"Foreign",
	)?;

	// create: rejected and nothing persists
	let err = create_conversation(&db, user, create_conversation_payload(Some(foreign.id))?);
	assert!(matches!(err, Err(Error::NotFound(_))));
	assert!(list_conversations(&db, user)?.is_empty());

	// switch: rejected and the existing link stays
	let created = create_conversation(&db, user, create_conversation_payload(Some(mine.id))?)?;
	let err = update_conversation(&db, user, created.id, update_payload(Some(Some(foreign.id))));
	assert!(matches!(err, Err(Error::NotFound(_))));
	assert_eq!(list_conversations(&db, user)?[0].artifact_id, Some(mine.id));
	Ok(())
}

#[test]
fn a_deleted_artifact_is_rejected_and_unlinked() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-artifact-deleted")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Design",
	)?;

	let linked = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;
	let plain = create_conversation(&db, user, create_conversation_payload(None)?)?;

	delete_artifact(&db, user, artifact.id)?;
	// deleting the artifact unlinks the live chat
	let listed = list_conversations(&db, user)?;
	let linked_after = listed.iter().find(|c| c.id == linked.id).expect("linked chat");
	assert_eq!(linked_after.artifact_id, None);

	// create with the deleted artifact is rejected
	let err = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?);
	assert!(matches!(err, Err(Error::NotFound(_))));

	// updating a plain chat to the deleted artifact is rejected and leaves it
	// plain
	let err = update_conversation(&db, user, plain.id, update_payload(Some(Some(artifact.id))));
	assert!(matches!(err, Err(Error::NotFound(_))));
	let listed = list_conversations(&db, user)?;
	assert_eq!(listed.len(), 2);
	assert!(listed.iter().all(|c| c.artifact_id.is_none()));
	Ok(())
}

/// The bytes of a real 1x1 transparent PNG so the media sniffer sees an image.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn png() -> Result<Vec<u8>> {
	use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
	BASE64.decode(PNG).map_err(|e| Error::Config(e.to_string()))
}

#[test]
fn virtual_fs_mounts_follow_the_artifact_link() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-tool-roots")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Design",
	)?;
	let linked = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;
	let plain = create_conversation(&db, user, create_conversation_payload(None)?)?;

	// linked chat: / is the chat workspace, /attachments its uploads
	// (read-only) and /artifact the design folder
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &linked)?;
	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;
	let linked_workspace = workspace_dir(&data_dir, user, linked.id)?;
	assert_eq!(fs.root().as_str(), linked_workspace.as_str());
	assert_eq!(
		fs.mount(MountPoint::Attachments).expect("attachments").root.as_str(),
		format!("{}/attachments", linked_workspace.as_str())
	);
	assert_eq!(
		fs.mount(MountPoint::Artifact).expect("artifact").root.as_str(),
		artifact_folder.as_ref().as_str()
	);
	assert_eq!(fs.mount(MountPoint::Artifact).expect("artifact").access, Access::ReadWrite);

	// plain chat: root and attachments only
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &plain)?;
	let plain_workspace = workspace_dir(&data_dir, user, plain.id)?;
	assert_eq!(fs.root().as_str(), plain_workspace.as_str());
	assert!(fs.mount(MountPoint::Artifact).is_none());

	// deleting the artifact unlinks the chat: /artifact is gone and the path
	// falls through to the chat root
	delete_artifact(&db, user, artifact.id)?;
	let unlinked = list_conversations(&db, user)?
		.into_iter()
		.find(|c| c.id == linked.id)
		.expect("linked chat");
	assert_eq!(unlinked.artifact_id, None);
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &unlinked)?;
	assert!(fs.mount(MountPoint::Artifact).is_none());
	let resolved =
		fs.resolve(&crate::core::handlers::filesystem::validate_relative("artifact/index.html")?)?;
	assert_eq!(resolved.point, MountPoint::Root);
	Ok(())
}

#[test]
fn workspace_file_route_serves_artifact_files_for_linked_chats() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-share-artifact")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Design",
	)?;
	let linked = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;

	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;
	let folder = artifact_folder.as_ref().as_str();
	write_test_file(folder, "assets/app.css", b"body{color:red}")?;
	write_test_file(folder, "index.html", b"<h1>artifact</h1>")?;
	write_test_file(folder, "pix.png", &png()?)?;

	let conversation_workspace = workspace_dir(&data_dir, user, linked.id)?;
	let chat_folder = conversation_workspace.as_str();
	write_test_file(chat_folder, "index.html", b"<h1>chat</h1>")?;
	write_test_file(chat_folder, "notes.txt", b"only in the chat")?;

	let file = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		linked.id,
		"artifact/assets/app.css",
	)?;
	assert_eq!(file.bytes, b"body{color:red}");
	assert_eq!(file.filename, "app.css");
	assert_eq!(file.media_type, ServeMediaType::Text);
	assert!(!file.media_type.inline_render());

	let file = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		linked.id,
		"artifact/index.html",
	)?;
	assert_eq!(file.bytes, b"<h1>artifact</h1>");

	let file = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		linked.id,
		"artifact/pix.png",
	)?;
	assert_eq!(file.media_type, ServeMediaType::Png);
	assert!(file.media_type.inline_render());

	// the chat root still serves the chat's own files
	let file = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		linked.id,
		"index.html",
	)?;
	assert_eq!(file.bytes, b"<h1>chat</h1>");
	let file = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		linked.id,
		"notes.txt",
	)?;
	assert_eq!(file.bytes, b"only in the chat");

	// a path inside /artifact that does not exist is not served
	let err = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		linked.id,
		"artifact/notes.txt",
	);
	assert!(matches!(err, Err(Error::NotFound(_))));

	// plain chats keep serving their own workspace
	let plain = create_conversation(&db, user, create_conversation_payload(None)?)?;
	let plain_workspace = workspace_dir(&data_dir, user, plain.id)?;
	write_test_file(plain_workspace.as_str(), "notes.txt", b"plain chat")?;
	let file = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		plain.id,
		"notes.txt",
	)?;
	assert_eq!(file.bytes, b"plain chat");
	assert_eq!(file.media_type, ServeMediaType::Text);
	Ok(())
}

#[test]
fn workspace_file_route_rejects_traversal_symlinks_and_foreign_chats() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-share-guards")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Design",
	)?;
	let linked = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;

	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;
	let folder = artifact_folder.as_ref().as_str();
	write_test_file(folder, "index.html", b"<h1>ok</h1>")?;
	write_test_file(folder, "assets/app.css", b"body{}")?;

	// a real file outside the artifact folder, reachable only by escaping it
	let escape_rel = format!("{user}/artifacts/escape.txt");
	write_test_file(data_dir.as_str(), &escape_rel, b"secret")?;
	let escape_path = format!("{}/{escape_rel}", data_dir.as_str());
	std::os::unix::fs::symlink(&escape_path, format!("{folder}/link.txt"))?;

	for raw_path in [
		"../escape.txt",
		"artifact/assets/../../escape.txt",
		"artifact/link.txt",
		"artifact/assets",
		"artifact/missing.html",
		"escape.txt",
	] {
		let err = load_workspace_file(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			user,
			linked.id,
			raw_path,
		);
		assert!(matches!(err, Err(Error::NotFound(_))), "{raw_path}");
	}

	// another user's linked chat reads as not found, artifact files included
	let other = seed_user(&db, UserId::new());
	let other_artifact = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		other,
		"Theirs",
	)?;
	let other_chat =
		create_conversation(&db, other, create_conversation_payload(Some(other_artifact.id))?)?;
	let other_folder = artifact_dir(&data_dir, other, other_artifact.id)?;
	write_test_file(other_folder.as_ref().as_str(), "index.html", b"<h1>theirs</h1>")?;
	let err = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		other_chat.id,
		"artifact/index.html",
	);
	assert!(matches!(err, Err(Error::NotFound(_))));
	Ok(())
}

fn conversation_payload_filed(
	artifact_id: Option<ArtifactId>,
	container: Option<Container>,
) -> Result<CreateConversationPayload> {
	Ok(CreateConversationPayload {
		title: None,
		private: None,
		provider: ProviderId::try_new("openrouter")?,
		model: AllowedModel::try_new("openai/gpt-4o-mini")?,
		effort: None,
		artifact_id,
		container,
	})
}

#[test]
fn a_conversation_moves_between_group_project_and_unfiled() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-filing")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let group = create_group(&db, user, "SON")?;
	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Voorra",
	)?;
	let other_user = seed_user(&db, UserId::new());
	let other_group = create_group(&db, other_user, "Theirs")?;
	let other_project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		other_user,
		"Theirs",
	)?;

	let created = create_conversation(
		&db,
		user,
		conversation_payload_filed(None, Some(Container::Group(group.id)))?,
	)?;
	assert_eq!(created.container, Container::Group(group.id));
	let json = serde_json::to_value(&created).map_err(|e| Error::Chat(e.to_string()))?;
	assert_eq!(json["group_id"], group.id.to_string());
	assert!(json["project_id"].is_null());

	// moving into a project replaces the group; the wire shape follows
	let moved = update_conversation(
		&db,
		user,
		created.id,
		parse_update(&format!(r#"{{"container":{{"kind":"project","id":"{}"}}}}"#, project.id))?,
	)?;
	assert_eq!(moved.container, Container::Project(project.id));
	assert_eq!(moved.container.group(), None);

	// an absent container leaves the filing in place
	let kept = update_conversation(&db, user, created.id, parse_update(r#"{"title":"kept"}"#)?)?;
	assert_eq!(kept.container, Container::Project(project.id));

	// unfiled clears it; a group value files it in the group
	let unfiled = update_conversation(
		&db,
		user,
		created.id,
		parse_update(r#"{"container":{"kind":"unfiled"}}"#)?,
	)?;
	assert_eq!(unfiled.container, Container::Unfiled);
	let refiled = update_conversation(
		&db,
		user,
		created.id,
		parse_update(&format!(r#"{{"container":{{"kind":"group","id":"{}"}}}}"#, group.id))?,
	)?;
	assert_eq!(refiled.container, Container::Group(group.id));

	// another user's group or project is rejected and leaves the filing as is
	let err = update_conversation(
		&db,
		user,
		created.id,
		parse_update(&format!(r#"{{"container":{{"kind":"group","id":"{}"}}}}"#, other_group.id))?,
	);
	assert!(matches!(err, Err(Error::NotFound(_))));
	let err = update_conversation(
		&db,
		user,
		created.id,
		parse_update(&format!(
			r#"{{"container":{{"kind":"project","id":"{}"}}}}"#,
			other_project.id
		))?,
	);
	assert!(matches!(err, Err(Error::NotFound(_))));
	assert_eq!(list_conversations(&db, user)?[0].container, Container::Group(group.id));

	// create with another user's container is rejected and persists nothing
	let err = create_conversation(
		&db,
		user,
		conversation_payload_filed(None, Some(Container::Project(other_project.id)))?,
	);
	assert!(matches!(err, Err(Error::NotFound(_))));
	assert_eq!(list_conversations(&db, user)?.len(), 1);
	Ok(())
}

#[test]
fn the_system_prompt_orders_sections_from_general_to_specific() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-prompt-order")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let project = project_handlers::create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		CreateProjectPayload {
			title: ProjectTitle::try_new("Voorra")?,
			description: None,
			instruction: Some(ProjectInstruction::try_new("use Dutch")?),
		},
	)?;
	let project_folder = project_handlers::project_dir(&data_dir, user, project.id)?;
	write_test_file(project_folder.as_ref().as_str(), "notes.txt", b"shared")?;

	let settings = UserSettings {
		system_instruction: Some(SystemInstruction::try_new("be brief")?),
		..Default::default()
	};
	user_settings_core::update_user_settings(&db, user, &settings)?;

	let memories_root = memories::memories_dir(&data_dir, user)?;
	write_test_file(memories_root.as_str(), "profile.md", b"Name: Sam")?;

	let conversation = create_conversation(
		&db,
		user,
		conversation_payload_filed(None, Some(Container::Project(project.id)))?,
	)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &conversation)?;

	let order = [
		"## Files",
		"- / — files this chat creates (read/write)",
		"- /attachments/ — files the user uploaded to this chat (read-only)",
		"- /project/ — the project's shared folder (read/write)",
		"## Earlier chats",
		"## User instruction",
		"be brief",
		"## User memories",
		"Name: Sam",
		"## Project\n",
		"## Project instruction",
		"use Dutch",
		"## Project files",
		"/project/notes.txt",
	];
	let mut last = 0;
	for needle in order {
		let at = prompt.find(needle).expect(needle);
		assert!(at >= last, "{needle} should come after the earlier section");
		last = at;
	}
	Ok(())
}

#[test]
fn the_files_section_lists_each_mount_for_the_chat_links() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-files-prompt")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();
	let project = create_project(&db, &data_dir, &limits, user, "Voorra")?;
	let design = create_design(&db, &data_dir, &limits, user, "Landing page")?;
	let system = create_design_system(&db, &data_dir, &limits, user, "Brand system")?;
	add_artifact_link(&db, user, design.id, system.id)?;

	// plain chat: the chat root and its read-only uploads only
	let plain = create_conversation(&db, user, create_conversation_payload(None)?)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &plain)?;
	assert!(prompt.contains("## Files"), "{prompt}");
	assert!(prompt.contains("- / — files this chat creates (read/write)"), "{prompt}");
	assert!(
		prompt.contains("- /attachments/ — files the user uploaded to this chat (read-only)"),
		"{prompt}"
	);
	assert!(!prompt.contains("- /project/"), "{prompt}");
	assert!(!prompt.contains("- /artifact/"), "{prompt}");
	assert!(!prompt.contains("- /design_system/"), "{prompt}");

	// project chat: /project is read/write
	let in_project = create_conversation(
		&db,
		user,
		conversation_payload_filed(None, Some(Container::Project(project.id)))?,
	)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &in_project)?;
	assert!(prompt.contains("- /project/ — the project's shared folder (read/write)"), "{prompt}");
	assert!(prompt.contains(prompts::PROJECT_SHARED_WORKSPACE), "{prompt}");

	// design chat: /artifact read/write and the linked /design_system read-only
	let design_chat =
		create_conversation(&db, user, create_conversation_payload(Some(design.id))?)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &design_chat)?;
	assert!(prompt.contains("- /artifact/ — this design's files (read/write)"), "{prompt}");
	assert!(
		prompt.contains("- /design_system/ — the design system's files (read-only)"),
		"{prompt}"
	);

	// design system chat: its own /design_system is read/write
	let system_chat =
		create_conversation(&db, user, create_conversation_payload(Some(system.id))?)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &system_chat)?;
	assert!(
		prompt.contains("- /design_system/ — the design system's files (read/write)"),
		"{prompt}"
	);
	assert!(!prompt.contains("- /artifact/"), "{prompt}");

	// design chat inside a project: /project is read-only
	let in_both = create_conversation(
		&db,
		user,
		conversation_payload_filed(Some(design.id), Some(Container::Project(project.id)))?,
	)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &in_both)?;
	assert!(prompt.contains("- /project/ — the project's shared folder (read-only)"), "{prompt}");
	assert!(prompt.contains(prompts::PROJECT_READONLY_FILES), "{prompt}");
	Ok(())
}

#[test]
fn the_private_prompt_still_carries_memories() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-private-prompt")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());

	let memories_root = memories::memories_dir(&data_dir, user)?;
	write_test_file(memories_root.as_str(), "profile.md", b"Name: Sam")?;

	let mut payload = conversation_payload_filed(None, None)?;
	payload.private = Some(crate::core::models::chat::conversations::Private::new(true));
	let conversation = create_conversation(&db, user, payload)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &conversation)?;

	assert!(prompt.contains("## User memories"), "{prompt}");
	assert!(prompt.contains("Name: Sam"), "{prompt}");
	Ok(())
}

fn create_design_system(
	db: &Database,
	data_dir: &DataDir,
	limits: &crate::core::models::config::StorageLimits,
	user: UserId,
	title: &str,
) -> Result<Artifact> {
	create_artifact(
		db,
		data_dir,
		limits,
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new(title)?,
			kind: ArtifactKind::DesignSystem,
		},
	)
}

#[test]
fn the_prompt_injects_linked_artifact_indexes_and_readme_without_other_contents() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-linked-prompt")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();

	let design = create_design(&db, &data_dir, &limits, user, "Landing page")?;
	let system = create_design_system(&db, &data_dir, &limits, user, "Brand system")?;
	add_artifact_link(&db, user, design.id, system.id)?;
	let system_folder = artifact_dir(&data_dir, user, system.id)?;
	write_test_file(
		system_folder.as_ref().as_str(),
		"tokens/colors.css",
		b":root { --brand: #123456; }",
	)?;
	write_test_file(
		system_folder.as_ref().as_str(),
		"README.md",
		b"Rules: square corners only, one accent per page.",
	)?;

	let conversation =
		create_conversation(&db, user, create_conversation_payload(Some(design.id))?)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &conversation)?;

	assert!(prompt.contains("## Linked artifacts"), "{prompt}");
	assert!(prompt.contains("Brand system (design_system)"), "{prompt}");
	assert!(prompt.contains("/design_system/tokens/colors.css"), "{prompt}");
	assert!(!prompt.contains("Artifact id:"), "{prompt}");
	assert!(!prompt.contains("read_linked_artifact"), "{prompt}");
	// the system's README rules travel with the index; other contents stay on disk
	assert!(prompt.contains("#### README.md"), "{prompt}");
	assert!(prompt.contains("one accent per page"), "{prompt}");
	assert!(!prompt.contains("--brand"), "{prompt}");
	Ok(())
}

#[test]
fn a_linked_readme_is_capped_and_a_missing_one_falls_back_to_names_only() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-linked-readme-cap")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();

	let design = create_design(&db, &data_dir, &limits, user, "Landing page")?;
	let system = create_design_system(&db, &data_dir, &limits, user, "Brand system")?;
	add_artifact_link(&db, user, design.id, system.id)?;
	let root = artifact_dir(&data_dir, user, system.id)?;
	let root = root.as_ref().as_str();

	// no README yet: the index alone, nothing inlined
	let section = linked_artifacts_section(&db, &data_dir, user, design.id)?;
	assert!(!section.contains("#### README.md"), "{section}");

	// oversized README: cut at the cap with a note pointing at the read tool
	let mut big = String::from("rule\n");
	while big.len() < super::LINKED_README_MAX_BYTES * 2 {
		big.push_str("rule\n");
	}
	write_test_file(root, "README.md", big.as_bytes())?;
	let section = linked_artifacts_section(&db, &data_dir, user, design.id)?;
	assert!(section.contains("#### README.md"), "{section}");
	assert!(section.contains("(README truncated; read the rest with `read_file`)"), "{section}");
	Ok(())
}

#[test]
fn the_design_system_prompt_carries_the_file_contract() {
	let section = prompts::design_contract(ArtifactKind::DesignSystem);
	for name in [
		"README.md",
		"tokens.css",
		"components/bundle.css",
		"components/bundle.js",
		"components/<Name>/README.md",
		"components/<Name>/preview.html",
		"preview/<group>.html",
		"index.html",
		"manifest.json",
		"fonts.googleapis.com",
	] {
		assert!(section.contains(name), "missing {name}: {section}");
	}
	// The contract lists the parts in the order the system is laid out in.
	let mut rest = section;
	for name in [
		"Overview",
		"Fonts",
		"Colour",
		"Spacing",
		"Shadows",
		"Corners",
		"Layouts",
		"Sizes",
		"Components",
	] {
		let at = rest.find(name).unwrap_or_else(|| panic!("missing {name} in order: {section}"));
		rest = &rest[at + name.len()..];
	}
	let design = prompts::artifact_section(ArtifactKind::Design);
	assert!(design.contains("/design_system/"), "{design}");
	assert!(!design.contains("manifest.json"), "{design}");
	assert!(!prompts::design_contract(ArtifactKind::Design).contains("manifest.json"));
}

#[test]
fn the_design_prompt_carries_the_canvas_contract() {
	let design = prompts::design_contract(ArtifactKind::Design);
	for name in [
		"canvas.json",
		"\"artboards\"",
		"\"file\"",
		"\"title\"",
		"\"x\"",
		"\"w\"",
		"\"annotations\"",
		"\"title1\"",
		"index.html",
		"render_preview",
	] {
		assert!(design.contains(name), "missing {name}: {design}");
	}
	assert!(!design.contains("manifest.json"), "{design}");
}

#[test]
fn artifact_prompts_point_at_the_studio_contract_tool() {
	for kind in [ArtifactKind::Design, ArtifactKind::DesignSystem] {
		let section = prompts::artifact_section(kind);
		assert!(section.contains("studio_contract"), "{section}");
		let contract = prompts::design_contract(kind);
		assert!(!contract.contains("empty space"), "{contract}");
	}
}

#[test]
fn a_chat_without_live_outgoing_links_gets_no_linked_section() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-linked-absent")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();

	let design = create_design(&db, &data_dir, &limits, user, "Landing page")?;
	let system = create_design_system(&db, &data_dir, &limits, user, "Brand system")?;

	// no links at all
	let conversation =
		create_conversation(&db, user, create_conversation_payload(Some(design.id))?)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &conversation)?;
	assert!(!prompt.contains("## Linked artifacts"), "{prompt}");

	// a link whose target is soft-deleted also disappears
	add_artifact_link(&db, user, design.id, system.id)?;
	delete_artifact(&db, user, system.id)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &conversation)?;
	assert!(!prompt.contains("## Linked artifacts"), "{prompt}");
	Ok(())
}

#[test]
fn the_linked_artifacts_section_truncates_the_file_index() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-linked-index")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();

	let design = create_design(&db, &data_dir, &limits, user, "Landing page")?;
	let system = create_design_system(&db, &data_dir, &limits, user, "Brand system")?;
	add_artifact_link(&db, user, design.id, system.id)?;
	let system_folder = artifact_dir(&data_dir, user, system.id)?;
	let root = system_folder.as_ref().as_str();

	// more entries than the per-link cap: the index is truncated
	for index in 0..(super::LINKED_ARTIFACTS_MAX_ENTRIES + 20) {
		write_test_file(root, &format!("token-{index}.css"), b"body {}")?;
	}
	let section = linked_artifacts_section(&db, &data_dir, user, design.id)?;
	assert!(section.contains("(index truncated)"), "{section}");

	// long names can still overflow the whole section; it is cut with a
	// note pointing at the read tool
	let mut long_name = String::new();
	while long_name.chars().count() < 180 {
		long_name.push('a');
	}
	let design2 = create_artifact(
		&db,
		&data_dir,
		&limits,
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new("Second")?,
			kind: ArtifactKind::Design,
		},
	)?;
	let system2 = create_design_system(&db, &data_dir, &limits, user, "Second system")?;
	add_artifact_link(&db, user, design2.id, system2.id)?;
	let root2 = artifact_dir(&data_dir, user, system2.id)?.as_ref().as_str().to_string();
	for index in 0..200 {
		write_test_file(&root2, &format!("{long_name}-{index}.css"), b"body {}")?;
	}
	let section = linked_artifacts_section(&db, &data_dir, user, design2.id)?;
	assert!(section.contains("(index truncated; read a file with `read_file`)"), "{section}");
	Ok(())
}

#[test]
fn virtual_fs_mounts_project_and_artifact_together() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-project-roots")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Voorra",
	)?;
	let artifact = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		"Design",
	)?;

	let in_project = create_conversation(
		&db,
		user,
		conversation_payload_filed(None, Some(Container::Project(project.id)))?,
	)?;
	let in_both = create_conversation(
		&db,
		user,
		conversation_payload_filed(Some(artifact.id), Some(Container::Project(project.id)))?,
	)?;

	let project_folder = project_handlers::project_dir(&data_dir, user, project.id)?;
	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;

	// project chat: /project is the shared folder, read/write
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &in_project)?;
	let project_mount = fs.mount(MountPoint::Project).expect("project mount");
	assert_eq!(project_mount.root.as_str(), project_folder.as_ref().as_str());
	assert_eq!(project_mount.access, Access::ReadWrite);
	assert_eq!(fs.primary_mount().point, MountPoint::Project);

	// artifact + project: /artifact is read/write and primary, /project stays
	// reachable read-only
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &in_both)?;
	let project_mount = fs.mount(MountPoint::Project).expect("project mount");
	assert_eq!(project_mount.root.as_str(), project_folder.as_ref().as_str());
	assert_eq!(project_mount.access, Access::ReadOnly);
	let artifact_mount = fs.mount(MountPoint::Artifact).expect("artifact mount");
	assert_eq!(artifact_mount.root.as_str(), artifact_folder.as_ref().as_str());
	assert_eq!(artifact_mount.access, Access::ReadWrite);
	assert_eq!(fs.primary_mount().point, MountPoint::Artifact);

	// workspace file route follows the virtual path
	write_test_file(project_folder.as_ref().as_str(), "notes.txt", b"shared")?;
	let file = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		in_project.id,
		"project/notes.txt",
	)?;
	assert_eq!(file.bytes, b"shared");
	let file = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		in_both.id,
		"project/notes.txt",
	)?;
	assert_eq!(file.bytes, b"shared");

	// deleting the project removes the mount: /project falls through to the
	// chat root, where no such file exists
	project_handlers::delete_project(&db, user, project.id)?;
	let after = list_conversations(&db, user)?
		.into_iter()
		.find(|c| c.id == in_project.id)
		.expect("project chat");
	assert_eq!(after.container, Container::Unfiled);
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &after)?;
	assert!(fs.mount(MountPoint::Project).is_none());
	let err = load_workspace_file(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		in_project.id,
		"project/notes.txt",
	);
	assert!(matches!(err, Err(Error::NotFound(_))));
	Ok(())
}

#[tokio::test]
async fn late_writes_after_delete_and_purge_create_no_rows() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-late-writes")?;
	let data_dir = data_dir_for(&dir)?;
	let db = Arc::new(db);
	let user = seed_user(&db, UserId::new());
	let conversation = create_conversation(&db, user, create_conversation_payload(None)?)?;
	let id = conversation.id;
	let message = Message::try_new_text(id, ChatRole::User, "late".to_string())?;
	let message_id = ChatMessageId::new();
	let now = Utc::now().to_rfc3339();

	let late_compaction = || {
		db.execute(
			COMPACTIONS_INSERT,
			vec![
				DbValue::Text(Uuid::new_v4().to_string()),
				DbValue::Text(id.to_string()),
				DbValue::Text("late".to_string()),
				DbValue::Text("[]".to_string()),
				DbValue::Integer(1),
				DbValue::Integer(1),
				DbValue::Text("openai/gpt-4o-mini".to_string()),
				DbValue::Null,
				DbValue::Text(now.clone()),
				DbValue::Text(user.to_string()),
			],
		)
	};
	let late_attachment = || {
		db.execute(
			ATTACHMENTS_INSERT,
			vec![
				DbValue::Text(message_id.to_string()),
				DbValue::Text(AttachmentId::new().to_string()),
				DbValue::Text(user.to_string()),
				DbValue::Text(id.to_string()),
				DbValue::Integer(1),
				DbValue::Text(now.clone()),
				DbValue::Text("text/plain".to_string()),
				DbValue::Text("late.txt".to_string()),
			],
		)
	};
	let late_progress = || {
		db.execute(
			MEMORY_PROGRESS_UPSERT,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text(user.to_string()),
				DbValue::Text(message_id.to_string()),
				DbValue::Text(now.clone()),
				DbValue::Text(now.clone()),
			],
		)
	};

	// The ownership precheck passed; a delete lands before the late writes.
	let prechecked = load_owned_conversation(&db, user, id)?;
	assert_eq!(prechecked.id, id);
	delete_conversation(&db, user, id)?;
	assert!(matches!(insert_message(&db, user, &message), Err(Error::NotFound(_))));
	assert_eq!(late_compaction()?, 0);
	assert_eq!(late_attachment()?, 0);
	assert_eq!(late_progress()?, 0);

	// The workspace purge drops the conversation row; the late-write guards
	// and foreign keys still refuse every insert.
	let old = (Utc::now() - chrono::Duration::hours(48)).to_rfc3339();
	db.execute(
		"UPDATE conversations SET deleted_at = ?2 WHERE id = ?1",
		vec![DbValue::Text(id.to_string()), DbValue::Text(old)],
	)?;
	tick_at(
		PurgeContext {
			db: Arc::clone(&db),
			data_dir: Arc::new(data_dir.clone()),
			limits: Arc::new(crate::core::models::config::StorageLimits::defaults()),
			streams: Arc::new(StreamRegistry::default()),
		},
		Utc::now(),
	)
	.await?;

	assert!(matches!(insert_message(&db, user, &message), Err(Error::NotFound(_))));
	assert_eq!(late_compaction()?, 0);
	assert_eq!(late_attachment()?, 0);
	assert_eq!(late_progress()?, 0);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM messages WHERE conversation_id = ?1",
			&[DbValue::Text(id.to_string())],
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM conversation_compactions WHERE conversation_id = ?1",
			&[DbValue::Text(id.to_string())],
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM memory_progress WHERE conversation_id = ?1",
			&[DbValue::Text(id.to_string())],
		)?,
		0
	);
	Ok(())
}

#[test]
fn memory_progress_upsert_is_scoped_to_the_owner() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-memory-progress-owner")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let id = seed_conversation(&db, &owner)?;
	let message_id = ChatMessageId::new();
	let now = Utc::now().to_rfc3339();

	let upsert = |user: UserId| {
		db.execute(
			MEMORY_PROGRESS_UPSERT,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text(user.to_string()),
				DbValue::Text(message_id.to_string()),
				DbValue::Text(now.clone()),
				DbValue::Text(now.clone()),
			],
		)
	};

	assert_eq!(upsert(other)?, 0);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM memory_progress WHERE conversation_id = ?1",
			&[DbValue::Text(id.to_string())],
		)?,
		0
	);

	assert_eq!(upsert(owner)?, 1);
	assert_eq!(upsert(other)?, 0);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM memory_progress WHERE conversation_id = ?1 AND user_id = ?2",
			&[DbValue::Text(id.to_string()), DbValue::Text(owner.to_string())],
		)?,
		1
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM memory_progress WHERE conversation_id = ?1 AND user_id = ?2",
			&[DbValue::Text(id.to_string()), DbValue::Text(other.to_string())],
		)?,
		0
	);
	Ok(())
}

#[test]
fn foreign_user_sql_mutations_match_no_rows() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-foreign-sql")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let id = seed_conversation(&db, &owner)?;
	let now = Utc::now().to_rfc3339();

	assert!(matches!(
		update_conversation(&db, other, id, parse_update(r#"{"title":"stolen"}"#)?),
		Err(Error::NotFound(_))
	));
	assert!(matches!(delete_conversation(&db, other, id), Err(Error::NotFound(_))));

	assert_eq!(
		db.execute(
			CONVERSATIONS_UPDATE_TITLE,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text("stolen".to_string()),
				DbValue::Text(other.to_string()),
			],
		)?,
		0
	);
	assert_eq!(
		db.execute(
			CONVERSATIONS_TOUCH,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text(now.clone()),
				DbValue::Text(other.to_string()),
			],
		)?,
		0
	);
	assert_eq!(
		db.execute(
			CONVERSATIONS_UPDATE_SETTINGS,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text("stolen".to_string()),
				DbValue::Text("openrouter".to_string()),
				DbValue::Text("openai/gpt-4o-mini".to_string()),
				DbValue::Null,
				DbValue::Null,
				DbValue::Null,
				DbValue::Null,
				DbValue::Integer(0),
				DbValue::Text(now.clone()),
				DbValue::Text(other.to_string()),
			],
		)?,
		0
	);
	assert_eq!(
		db.execute(
			CONVERSATIONS_SOFT_DELETE,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text(now.clone()),
				DbValue::Text(other.to_string()),
			],
		)?,
		0
	);
	assert!(row_exists(&db, owner, &id)?);

	// Once the owner soft-deletes it, the deleted_at predicate blocks writes.
	assert_eq!(
		db.execute(
			CONVERSATIONS_SOFT_DELETE,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text(now.clone()),
				DbValue::Text(owner.to_string()),
			],
		)?,
		1
	);
	assert_eq!(
		db.execute(
			CONVERSATIONS_UPDATE_TITLE,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text("after delete".to_string()),
				DbValue::Text(owner.to_string()),
			],
		)?,
		0
	);
	Ok(())
}

#[test]
fn message_and_bulk_payloads_enforce_their_caps() -> Result<()> {
	let long = "x".repeat(MESSAGE_MAX_CHARS + 1);
	let body = serde_json::json!({ "content": long }).to_string();
	assert!(serde_json::from_str::<SendMessagePayload>(&body).is_err());

	// four distinct attachments are accepted; a fifth, or a duplicate id, is not
	let inputs: Vec<_> = (0..=MAX_ATTACHMENTS)
		.map(|_| {
			serde_json::json!({
				"id": AttachmentId::new(),
				"file_name": "a.txt"
			})
		})
		.collect();
	let too_many =
		serde_json::json!({ "content": "hi", "attachments": inputs.clone() }).to_string();
	assert!(serde_json::from_str::<SendMessagePayload>(&too_many).is_err());

	let duplicate = serde_json::json!({
		"content": "hi",
		"attachments": [inputs[0].clone(), inputs[0].clone()]
	})
	.to_string();
	assert!(serde_json::from_str::<SendMessagePayload>(&duplicate).is_err());
	let accepted = serde_json::json!({
		"content": "hi",
		"attachments": inputs[..MAX_ATTACHMENTS].to_vec()
	})
	.to_string();
	assert_eq!(
		serde_json::from_str::<SendMessagePayload>(&accepted)
			.map_err(|e| Error::Chat(e.to_string()))?
			.attachments()
			.map(|inputs| inputs.len()),
		Some(MAX_ATTACHMENTS)
	);

	let mut ids = Vec::new();
	for _ in 0..=MAX_BULK_CONVERSATIONS {
		ids.push(ConversationId::new());
	}
	let too_many_ids = serde_json::json!({ "ids": ids }).to_string();
	assert!(serde_json::from_str::<BulkConversationPayload>(&too_many_ids).is_err());
	Ok(())
}

#[tokio::test]
async fn attachment_insert_is_transactional_and_reverts_finalized_names() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-attachment-tx")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_conversation(&db, user, create_conversation_payload(None)?)?;
	let name = UploadFileName::try_new("notes.md")?;
	let pending = attachments::upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name.clone()),
		b"hello".to_vec(),
	)
	.await?;
	let storage = UserStorage::for_user(
		&data_dir,
		user,
		&crate::core::models::config::StorageLimits::defaults(),
	)?;
	let user_root = storage.root().clone();
	let message = Message::try_new_text(conversation.id, ChatRole::User, "hi".to_string())?;

	// 1) six attachments exceed the cap before anything is finalized or stored
	let too_many: Vec<_> = (0..=MAX_ATTACHMENTS)
		.map(|_| AttachmentInput {
			id: AttachmentId::new(),
			file_name: None,
		})
		.collect();
	assert!(
		insert_user_message_with_attachments(
			&db,
			&storage,
			&crate::core::models::config::StorageLimits::defaults(),
			user,
			&message,
			Some(too_many)
		)
		.is_err()
	);

	// 2) one valid pending file plus one missing id fails without persisting a
	// message and leaves the valid upload pending for a retry.
	let missing = AttachmentId::new();
	let err = insert_user_message_with_attachments(
		&db,
		&storage,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		&message,
		Some(vec![
			AttachmentInput {
				id: pending.id,
				file_name: Some(name.clone()),
			},
			AttachmentInput {
				id: missing,
				file_name: None,
			},
		]),
	);
	assert!(matches!(err, Err(Error::Chat(_))));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM messages WHERE conversation_id = ?1",
			&[DbValue::Text(conversation.id.to_string())],
		)?,
		0
	);
	let pending_rel = fs_handlers::validate_relative(&format!(
		"workspaces/{}/attachments/.pending/notes.md",
		conversation.id
	))?;
	assert!(fs_handlers::exists_under(&user_root, &pending_rel)?);

	// 3) the valid upload alone inserts the message, row and touch together
	insert_user_message_with_attachments(
		&db,
		&storage,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		&message,
		Some(vec![AttachmentInput {
			id: pending.id,
			file_name: Some(name.clone()),
		}]),
	)?;
	assert_eq!(
		db.count(
			"SELECT count(*) FROM messages WHERE conversation_id = ?1",
			&[DbValue::Text(conversation.id.to_string())],
		)?,
		1
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM message_attachments WHERE conversation_id = ?1",
			&[DbValue::Text(conversation.id.to_string())],
		)?,
		1
	);
	assert!(!fs_handlers::exists_under(&user_root, &pending_rel)?);
	let stored_rel = fs_handlers::validate_relative(&format!(
		"workspaces/{}/attachments/notes.md",
		conversation.id
	))?;
	assert!(fs_handlers::exists_under(&user_root, &stored_rel)?);
	let named_rows = db.count(
		"SELECT count(*) FROM message_attachments WHERE conversation_id = ?1 AND file_name = ?2",
		&[DbValue::Text(conversation.id.to_string()), DbValue::Text("notes.md".to_string())],
	)?;
	assert_eq!(named_rows, 1);

	// 4) a transaction failure after finalization reverts the renamed file back
	// to pending and leaves no message or attachment rows.
	let second = create_conversation(&db, user, create_conversation_payload(None)?)?;
	let pending2 = attachments::upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		second.id,
		Some(name.clone()),
		b"world".to_vec(),
	)
	.await?;
	let message2 = Message::try_new_text(second.id, ChatRole::User, "again".to_string())?;
	delete_conversation(&db, user, second.id)?;
	let late = insert_user_message_with_attachments(
		&db,
		&storage,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		&message2,
		Some(vec![AttachmentInput {
			id: pending2.id,
			file_name: Some(name),
		}]),
	);
	assert!(late.is_err());
	let pending_rel2 = fs_handlers::validate_relative(&format!(
		"workspaces/{}/attachments/.pending/notes.md",
		second.id
	))?;
	assert!(fs_handlers::exists_under(&user_root, &pending_rel2)?);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM messages WHERE conversation_id = ?1",
			&[DbValue::Text(second.id.to_string())],
		)?,
		0
	);
	Ok(())
}

#[tokio::test]
async fn an_uploaded_preview_html_is_readable_at_its_attachment_path() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-upload-path")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();
	let artifact = create_design(&db, &data_dir, &limits, user, "Landing page")?;
	let conversation =
		create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;
	let content = b"<!-- @dsCard group=\"Banner\" height=612 -->\n<h1>preview</h1>".to_vec();

	// upload keeps the original name and extension; no id in the stored name
	let saved = attachments::upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(UploadFileName::try_new("preview.html")?),
		content.clone(),
	)
	.await?;
	assert_eq!(saved.file_name.as_ref().map(|n| n.as_str()), Some("preview.html"));

	let storage = UserStorage::for_user(&data_dir, user, &limits)?;
	let message = Message::try_new_text(conversation.id, ChatRole::User, "use this".to_string())?;
	insert_user_message_with_attachments(
		&db,
		&storage,
		&limits,
		user,
		&message,
		Some(vec![AttachmentInput {
			id: saved.id,
			file_name: saved.file_name.clone(),
		}]),
	)?;

	// the agent reads it at /attachments/preview.html from a design chat
	let fs = VirtualFs::for_conversation(&db, &data_dir, user, &conversation)?;
	let tool_ctx = ToolContext {
		fs,
		memories: memories::memories_dir(&data_dir, user)?,
		storage_root: fs_handlers::safe_path(data_dir.as_str(), &user.to_string())?,
		search: None,
		user_id: user,
		db: None,
		artifact_id: Some(artifact.id),
		project_id: None,
		group_id: None,
		conversation_id: conversation.id,
		conversation_private: crate::core::models::chat::conversations::Private::new(false),
		limits,
	};
	let read = ToolCall {
		id: "call-1".to_string(),
		name: "read_file".to_string(),
		arguments_json: r#"{"path":"/attachments/preview.html"}"#.to_string(),
	};
	match chat_tools::execute_tool(&read, &tool_ctx)? {
		ToolOutput::Text(text) => {
			assert_eq!(text, String::from_utf8_lossy(&content));
		},
		ToolOutput::Image(_) => return Err(Error::Chat("expected text output".to_string())),
	}
	let listing = ToolCall {
		id: "call-2".to_string(),
		name: "list_files".to_string(),
		arguments_json: "{}".to_string(),
	};
	match chat_tools::execute_tool(&listing, &tool_ctx)? {
		ToolOutput::Text(text) => {
			assert!(text.contains("attachments/preview.html"), "{text}");
			assert!(text.contains("artifact/"), "{text}");
		},
		ToolOutput::Image(_) => return Err(Error::Chat("expected text output".to_string())),
	}
	// the prompt names the same path the tools resolve
	let stored = attachments::load_attachment(&db, &data_dir, &limits, user, saved.id)?;
	assert_eq!(stored.bytes, content);
	Ok(())
}

#[test]
fn history_inlines_images_only_for_the_current_message_within_budget() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-inline-images")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_conversation(&db, user, create_conversation_payload(None)?)?;

	let image_id = AttachmentId::new();
	let text_id = AttachmentId::new();
	let old_message = Message::try_new_text(conversation.id, ChatRole::User, "old".to_string())?;
	let mut old = old_message.clone();
	old.attachments = vec![
		MessageAttachment::try_new(
			old.id,
			image_id,
			user,
			conversation.id,
			Some(UploadFileName::try_new("photo.jpg")?),
			StoredBytes::new(123),
			ServeMediaType::Jpeg,
		)?,
		MessageAttachment::try_new(
			old.id,
			text_id,
			user,
			conversation.id,
			Some(UploadFileName::try_new("notes.md")?),
			StoredBytes::new(45),
			ServeMediaType::Text,
		)?,
	];

	// older history never reads missing attachment files: only bounded
	// metadata references are produced.
	let old_called = to_chat_message(&old, &data_dir, user, false)?;
	match old_called.content {
		ChatContent::Multimodal(parts) => {
			assert!(parts.iter().all(|part| matches!(part, ChatPart::Text(_))));
			let text = parts
				.iter()
				.filter_map(|part| match part {
					ChatPart::Text(text) => Some(text.as_str()),
					_ => None,
				})
				.collect::<Vec<_>>()
				.join("\n");
			assert!(text.contains("call view_image with the path"));
			assert!(text.contains("/attachments/photo.jpg"), "{text}");
			assert!(text.contains("read_file at \"/attachments/notes.md\""), "{text}");
			assert!(text.contains("not inlined in history"));
		},
		_ => return Err(Error::Chat("expected multimodal older message".to_string())),
	}

	// current message: a small image inlines; a sparse over-limit image falls
	// back to a metadata reference without reading its bytes.
	let small_id = AttachmentId::new();
	let big_id = AttachmentId::new();
	let message = Message::try_new_text(conversation.id, ChatRole::User, "new".to_string())?;
	let attachment_dir = format!("{user}/workspaces/{}/attachments", conversation.id);
	write_test_file(data_dir.as_str(), &format!("{attachment_dir}/small.jpg"), b"small")?;
	let big_rel = fs_handlers::validate_relative(&format!("{attachment_dir}/big.jpg"))?;
	let big_path = fs_handlers::safe_path(data_dir.as_str(), big_rel.as_str())?;
	let big_file = std::fs::File::create(big_path.as_str())?;
	big_file.set_len(attachments::INLINE_IMAGE_MAX_BYTES + 1)?;
	let mut current = message.clone();
	current.attachments = vec![
		MessageAttachment::try_new(
			current.id,
			small_id,
			user,
			conversation.id,
			Some(UploadFileName::try_new("small.jpg")?),
			StoredBytes::new(5),
			ServeMediaType::Jpeg,
		)?,
		MessageAttachment::try_new(
			current.id,
			big_id,
			user,
			conversation.id,
			Some(UploadFileName::try_new("big.jpg")?),
			StoredBytes::new(attachments::INLINE_IMAGE_MAX_BYTES + 1),
			ServeMediaType::Jpeg,
		)?,
	];
	let current_called = to_chat_message(&current, &data_dir, user, true)?;
	match current_called.content {
		ChatContent::Multimodal(parts) => {
			let images = parts.iter().filter(|part| matches!(part, ChatPart::Image { .. })).count();
			let omitted = parts.iter().any(
				|part| matches!(part, ChatPart::Text(text) if text.contains("over the inline image budget")),
			);
			assert_eq!(images, 1);
			assert!(omitted);
		},
		_ => return Err(Error::Chat("expected multimodal current message".to_string())),
	}
	Ok(())
}

#[test]
fn payload_constructors_enforce_the_same_caps_as_deserialization() -> Result<()> {
	let long = "x".repeat(MESSAGE_MAX_CHARS + 1);
	assert!(matches!(SendMessagePayload::try_new(long, None), Err(Error::Chat(_))));
	let too_many_attachments: Vec<AttachmentInput> = (0..=MAX_ATTACHMENTS)
		.map(|_| AttachmentInput {
			id: AttachmentId::new(),
			file_name: None,
		})
		.collect();
	assert!(matches!(
		SendMessagePayload::try_new("hi".to_string(), Some(too_many_attachments)),
		Err(Error::Chat(_))
	));
	let too_many_ids: Vec<ConversationId> =
		(0..=MAX_BULK_CONVERSATIONS).map(|_| ConversationId::new()).collect();
	assert!(matches!(BulkConversationPayload::try_new(too_many_ids), Err(Error::Chat(_))));
	Ok(())
}

#[test]
fn workspace_preview_tokens_are_scoped_to_owner_conversation_and_lifetime() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-ws-preview-token")?;
	let data_dir = data_dir_for(&dir)?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let secret = JwtSecret::try_new("p".repeat(64))?;
	let chat = create_conversation(&db, owner, create_conversation_payload(None)?)?;
	let sibling = create_conversation(&db, owner, create_conversation_payload(None)?)?;

	let minted = mint_workspace_preview_token(&db, owner, chat.id, &secret)?;
	let token = minted.token;
	assert_eq!(verify_workspace_preview_token(&token, &secret, chat.id)?.user_id, owner);
	let second = mint_workspace_preview_token(&db, owner, chat.id, &secret)?;
	assert_ne!(minted.jti, second.jti);

	// The conversation id is part of the claim: the token does not open a sibling.
	assert!(matches!(
		verify_workspace_preview_token(&token, &secret, sibling.id),
		Err(Error::InvalidToken)
	));
	// The artifact preview audience does not open a workspace either.
	let artifact = create_design(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		"Design",
	)?;
	let artifact_token = mint_preview_token(&db, owner, artifact.id, &secret)?;
	assert!(verify_workspace_preview_token(&artifact_token.token, &secret, chat.id).is_err());

	// A different signing key rejects the token.
	let wrong_secret = JwtSecret::try_new("q".repeat(64))?;
	assert!(verify_workspace_preview_token(&token, &wrong_secret, chat.id).is_err());

	// Only the owner gets a token; a foreign or deleted chat reads as not found.
	let foreign_chat = create_conversation(&db, other, create_conversation_payload(None)?)?;
	assert!(matches!(
		mint_workspace_preview_token(&db, owner, foreign_chat.id, &secret),
		Err(Error::NotFound(_))
	));
	delete_conversation(&db, owner, chat.id)?;
	assert!(matches!(
		mint_workspace_preview_token(&db, owner, chat.id, &secret),
		Err(Error::NotFound(_))
	));

	// An expired token with the right audience is still rejected.
	let claims = WorkspacePreviewClaims {
		sub: owner,
		conv: chat.id,
		aud: WORKSPACE_PREVIEW_TOKEN_AUDIENCE.to_string(),
		exp: UnixSeconds::new(1),
		iat: UnixSeconds::new(1),
		jti: JwtId::new(),
		sv: SessionVersion::initial(),
	};
	let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes())
		.map_err(|e| Error::Auth(e.to_string()))?;
	let expired = PreviewToken::new(
		jsonwebtoken::encode(&jsonwebtoken::Header::default(), &claims, &key)
			.map_err(|e| Error::Auth(e.to_string()))?,
	);
	assert!(verify_workspace_preview_token(&expired, &secret, chat.id).is_err());
	Ok(())
}

#[test]
fn workspace_preview_tokens_require_the_live_session_version() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-ws-preview-session")?;
	let user = seed_user(&db, UserId::new());
	let secret = JwtSecret::try_new("p".repeat(64))?;
	let chat = create_conversation(&db, user, create_conversation_payload(None)?)?;

	let minted = mint_workspace_preview_token(&db, user, chat.id, &secret)?;
	assert_eq!(
		verify_workspace_preview_session(&db, &minted.token, &secret, chat.id)?.user_id,
		user
	);

	// A password reset bumps the generation: the live preview token is dead.
	db.execute(
		"UPDATE users SET session_version = session_version + 1 WHERE id = ?1",
		vec![DbValue::Text(user.to_string())],
	)?;
	assert!(matches!(
		verify_workspace_preview_session(&db, &minted.token, &secret, chat.id),
		Err(Error::InvalidToken)
	));

	// A token without the `sv` claim fails decoding.
	let claims = serde_json::json!({
		"sub": user.to_string(),
		"conv": chat.id.to_string(),
		"aud": WORKSPACE_PREVIEW_TOKEN_AUDIENCE,
		"exp": 2_000_000_000usize,
		"iat": 1_700_000_000usize,
		"jti": JwtId::new().to_string(),
	});
	let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes())
		.map_err(|e| Error::Auth(e.to_string()))?;
	let legacy = PreviewToken::new(
		jsonwebtoken::encode(&jsonwebtoken::Header::default(), &claims, &key)
			.map_err(|e| Error::Auth(e.to_string()))?,
	);
	assert!(verify_workspace_preview_token(&legacy, &secret, chat.id).is_err());
	Ok(())
}
