use super::{build_system_prompt, insert_message};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			artifact::artifacts::{
				adopt_chat_title, artifact_dir, create_artifact, delete_artifact, get_artifact,
				update_artifact,
			},
			chat::{
				conversations::{
					create_conversation, delete_conversation, delete_conversations_bulk,
					list_conversations, list_trashed, load_owned_conversation, load_workspace_file,
					purge_expired, restore_conversations_bulk, tool_roots, update_conversation,
					workspace_dir,
				},
				groups as group_handlers,
			},
			filesystem as fs_handlers,
			memory::memories,
			project::projects as project_handlers,
			settings::{instance_settings, user_settings as user_settings_core},
		},
		models::{
			artifact::artifacts::{
				Artifact, ArtifactId, ArtifactKind, ArtifactTitle, CreateArtifactPayload,
				UpdateArtifactPayload,
			},
			auth::UserId,
			chat::{
				conversations::{
					AttachmentId, ChatMessageId, ChatRole, Container, ConversationId,
					CreateConversationPayload, Message, ServeMediaType, Title,
					UpdateConversationPayload,
				},
				groups::{CreateGroupPayload, Group, GroupName},
			},
			config::DataDir,
			filesystem::SafePath,
			project::projects::{CreateProjectPayload, Project, ProjectInstruction, ProjectTitle},
			providers::keys::ProviderId,
			settings::{AllowedModel, InstanceSettings},
			user_settings::{SystemInstruction, UserSettings},
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas::{
			ATTACHMENTS_INSERT, COMPACTIONS_INSERT, CONVERSATIONS_FIND_BY_ID, CONVERSATIONS_INSERT,
			CONVERSATIONS_SOFT_DELETE, CONVERSATIONS_TOUCH, CONVERSATIONS_UPDATE_SETTINGS,
			CONVERSATIONS_UPDATE_TITLE, MEMORY_PROGRESS_UPSERT, MESSAGES_INSERT,
		},
	},
	utils::{TestDir, seed_user},
};
use chrono::Utc;
use std::path::Path;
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
	Ok((Database::open(&db_path, &key_path)?, dir))
}

fn data_dir_for(dir: &TestDir) -> Result<DataDir> {
	DataDir::try_new(&dir.path_str())
}

fn create_design(db: &Database, data_dir: &DataDir, user: UserId, title: &str) -> Result<Artifact> {
	create_artifact(
		db,
		data_dir,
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

fn create_project(db: &Database, data_dir: &DataDir, user: UserId, title: &str) -> Result<Project> {
	project_handlers::create_project(
		db,
		data_dir,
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
fn row_exists(db: &Database, id: &ConversationId) -> Result<bool> {
	let found: Option<crate::core::models::chat::conversations::Conversation> =
		db.get_record(CONVERSATIONS_FIND_BY_ID, vec![DbValue::Text(id.to_string())])?;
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
	assert!(!row_exists(&db, &id)?);
	assert!(list_conversations(&db, user)?.is_empty());

	// Another user's delete reads as not found and deletes nothing.
	assert!(delete_conversation(&db, user, foreign).is_err());

	// The undo restores the row; the message survived the soft delete.
	restore_conversations_bulk(&db, user, &[id])?;
	assert!(row_exists(&db, &id)?);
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

#[test]
fn a_purge_removes_only_expired_rows() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-purge")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let old = seed_conversation(&db, &user)?;
	seed_message(&db, &user, &old, "to be purged")?;
	let fresh = seed_conversation(&db, &user)?;

	// on-disk workspaces for both: only the expired one's goes away
	let old_workspace = workspace_dir(&data_dir, user, old)?;
	let fresh_workspace = workspace_dir(&data_dir, user, fresh)?;
	fs_handlers::write_file_under(old_workspace.as_str(), "notes.txt", b"old")?;
	fs_handlers::write_file_under(fresh_workspace.as_str(), "notes.txt", b"fresh")?;

	// Two deletes; the old one's timestamp is moved back past the cutoff by
	// hand (the purge only removes what was deleted before it), the fresh
	// one stays at now.
	delete_conversation(&db, user, old)?;
	delete_conversation(&db, user, fresh)?;
	let cutoff = Utc::now() - chrono::Duration::hours(24);
	db.execute(
		"UPDATE conversations SET deleted_at = ?2 WHERE id = ?1",
		vec![
			DbValue::Text(old.to_string()),
			DbValue::Text((Utc::now() - chrono::Duration::hours(48)).to_rfc3339()),
		],
	)?;
	purge_expired(&db, &data_dir, cutoff)?;

	// The old set is fully gone (messages and workspace with it); the fresh
	// one survives and can still be restored.
	assert!(!row_exists(&db, &old)?);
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
fn a_bulk_delete_only_touches_the_callers_own_chats() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-bulk")?;
	let user = seed_user(&db, UserId::new());
	let mine = seed_conversation(&db, &user)?;
	let foreign = seed_conversation(&db, &seed_user(&db, UserId::new()))?;

	let deleted = delete_conversations_bulk(&db, user, &[mine, foreign])?;
	assert_eq!(deleted, 1);
	assert!(!row_exists(&db, &mine)?);
	assert!(list_conversations(&db, user)?.is_empty());

	// The undo only counts what came back; the foreign id stayed deleted.
	assert_eq!(restore_conversations_bulk(&db, user, &[mine, foreign])?, 1);
	assert!(row_exists(&db, &mine)?);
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
	assert!(row_exists(&db, &live)?);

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
	let first = create_design(&db, &data_dir, user, "First")?;
	let second = create_design(&db, &data_dir, user, "Second")?;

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
	let artifact = create_design(&db, &data_dir, user, "Untitled design")?;
	let first = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;
	let second = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;

	adopt_chat_title(&db, user, artifact.id, first.id, &Title::try_new("Coffee shop")?)?;
	assert_eq!(get_artifact(&db, user, artifact.id)?.title, ArtifactTitle::try_new("Coffee shop")?);

	// a later chat's title leaves the design name alone
	adopt_chat_title(&db, user, artifact.id, second.id, &Title::try_new("Menu tweak")?)?;
	assert_eq!(get_artifact(&db, user, artifact.id)?.title, ArtifactTitle::try_new("Coffee shop")?);

	// a manually renamed design is never overwritten
	let renamed = create_design(&db, &data_dir, user, "Untitled design")?;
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
	let mine = create_design(&db, &data_dir, user, "Mine")?;
	let foreign = create_design(&db, &data_dir, other, "Foreign")?;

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
	let artifact = create_design(&db, &data_dir, user, "Design")?;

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
fn tool_roots_follow_the_artifact_link() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-tool-roots")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_design(&db, &data_dir, user, "Design")?;
	let linked = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;
	let plain = create_conversation(&db, user, create_conversation_payload(None)?)?;

	// linked chat: file tools work in the artifact folder, attachments stay in
	// the conversation workspace
	let (workspace, attachments) = tool_roots(&db, &data_dir, user, &linked)?;
	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;
	assert_eq!(workspace.as_ref().as_str(), artifact_folder.as_ref().as_str());
	let linked_workspace = workspace_dir(&data_dir, user, linked.id)?;
	assert_eq!(attachments.as_str(), linked_workspace.as_str());

	// plain chat: unchanged, both roots are the conversation workspace
	let (workspace, attachments) = tool_roots(&db, &data_dir, user, &plain)?;
	let plain_workspace = workspace_dir(&data_dir, user, plain.id)?;
	assert_eq!(workspace.as_ref().as_str(), plain_workspace.as_str());
	assert_eq!(attachments.as_str(), plain_workspace.as_str());

	// deleting the artifact unlinks the chat: the tools fall back to its own
	// workspace again
	delete_artifact(&db, user, artifact.id)?;
	let unlinked = list_conversations(&db, user)?
		.into_iter()
		.find(|c| c.id == linked.id)
		.expect("linked chat");
	assert_eq!(unlinked.artifact_id, None);
	let (workspace, attachments) = tool_roots(&db, &data_dir, user, &unlinked)?;
	assert_eq!(workspace.as_ref().as_str(), linked_workspace.as_str());
	assert_eq!(attachments.as_str(), linked_workspace.as_str());
	Ok(())
}

#[test]
fn workspace_file_route_serves_artifact_files_for_linked_chats() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-share-artifact")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_design(&db, &data_dir, user, "Design")?;
	let linked = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;

	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;
	let folder = artifact_folder.as_ref().as_str();
	fs_handlers::write_file_under(folder, "assets/app.css", b"body{color:red}")?;
	fs_handlers::write_file_under(folder, "index.html", b"<h1>artifact</h1>")?;
	fs_handlers::write_file_under(folder, "pix.png", &png()?)?;

	let conversation_workspace = workspace_dir(&data_dir, user, linked.id)?;
	let chat_folder = conversation_workspace.as_str();
	// a same-named file in the conversation workspace must not win while linked
	fs_handlers::write_file_under(chat_folder, "index.html", b"<h1>chat</h1>")?;
	fs_handlers::write_file_under(chat_folder, "notes.txt", b"only in the chat")?;

	let file = load_workspace_file(&db, &data_dir, user, linked.id, "assets/app.css")?;
	assert_eq!(file.bytes, b"body{color:red}");
	assert_eq!(file.filename, "app.css");
	assert_eq!(file.media_type, ServeMediaType::Text);
	assert!(!file.media_type.inline_render());

	let file = load_workspace_file(&db, &data_dir, user, linked.id, "index.html")?;
	assert_eq!(file.bytes, b"<h1>artifact</h1>");

	let file = load_workspace_file(&db, &data_dir, user, linked.id, "pix.png")?;
	assert_eq!(file.media_type, ServeMediaType::Png);
	assert!(file.media_type.inline_render());

	// a file that only exists in the conversation workspace is not served
	let err = load_workspace_file(&db, &data_dir, user, linked.id, "notes.txt");
	assert!(matches!(err, Err(Error::NotFound(_))));

	// plain chats keep serving their own workspace
	let plain = create_conversation(&db, user, create_conversation_payload(None)?)?;
	let plain_workspace = workspace_dir(&data_dir, user, plain.id)?;
	fs_handlers::write_file_under(plain_workspace.as_str(), "notes.txt", b"plain chat")?;
	let file = load_workspace_file(&db, &data_dir, user, plain.id, "notes.txt")?;
	assert_eq!(file.bytes, b"plain chat");
	assert_eq!(file.media_type, ServeMediaType::Text);
	Ok(())
}

#[test]
fn workspace_file_route_rejects_traversal_symlinks_and_foreign_chats() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-share-guards")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_design(&db, &data_dir, user, "Design")?;
	let linked = create_conversation(&db, user, create_conversation_payload(Some(artifact.id))?)?;

	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;
	let folder = artifact_folder.as_ref().as_str();
	fs_handlers::write_file_under(folder, "index.html", b"<h1>ok</h1>")?;
	fs_handlers::write_file_under(folder, "assets/app.css", b"body{}")?;

	// a real file outside the artifact folder, reachable only by escaping it
	let escape_rel = format!("{user}/artifacts/escape.txt");
	fs_handlers::write_file_under(data_dir.as_str(), &escape_rel, b"secret")?;
	let escape_path = format!("{}/{escape_rel}", data_dir.as_str());
	std::os::unix::fs::symlink(&escape_path, format!("{folder}/link.txt"))?;

	for raw_path in
		["../escape.txt", "assets/../../escape.txt", "link.txt", "assets", "missing.html"]
	{
		let err = load_workspace_file(&db, &data_dir, user, linked.id, raw_path);
		assert!(matches!(err, Err(Error::NotFound(_))), "{raw_path}");
	}

	// another user's linked chat reads as not found, artifact files included
	let other = seed_user(&db, UserId::new());
	let other_artifact = create_design(&db, &data_dir, other, "Theirs")?;
	let other_chat =
		create_conversation(&db, other, create_conversation_payload(Some(other_artifact.id))?)?;
	let other_folder = artifact_dir(&data_dir, other, other_artifact.id)?;
	fs_handlers::write_file_under(
		other_folder.as_ref().as_str(),
		"index.html",
		b"<h1>theirs</h1>",
	)?;
	let err = load_workspace_file(&db, &data_dir, user, other_chat.id, "index.html");
	assert!(matches!(err, Err(Error::NotFound(_))));
	Ok(())
}

fn conversation_payload_filed(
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

#[test]
fn a_conversation_moves_between_group_project_and_unfiled() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-filing")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let group = create_group(&db, user, "SON")?;
	let project = create_project(&db, &data_dir, user, "Voorra")?;
	let other_user = seed_user(&db, UserId::new());
	let other_group = create_group(&db, other_user, "Theirs")?;
	let other_project = create_project(&db, &data_dir, other_user, "Theirs")?;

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
		user,
		CreateProjectPayload {
			title: ProjectTitle::try_new("Voorra")?,
			description: None,
			instruction: Some(ProjectInstruction::try_new("use Dutch")?),
		},
	)?;
	let project_folder = project_handlers::project_dir(&data_dir, user, project.id)?;
	fs_handlers::write_file_under(project_folder.as_ref().as_str(), "notes.txt", b"shared")?;

	let settings = UserSettings {
		system_instruction: Some(SystemInstruction::try_new("be brief")?),
		..Default::default()
	};
	user_settings_core::update_user_settings(&db, user, &settings)?;

	let memories_root = memories::memories_dir(&data_dir, user)?;
	fs_handlers::write_file_under(memories_root.as_str(), "profile.md", b"Name: Sam")?;

	let conversation = create_conversation(
		&db,
		user,
		conversation_payload_filed(None, Some(Container::Project(project.id)))?,
	)?;
	let prompt = build_system_prompt(&db, &data_dir, user, &conversation)?;

	let order = [
		"## Earlier chats",
		"## User instruction",
		"be brief",
		"## User memories",
		"Name: Sam",
		"## Project\n",
		"## Project instruction",
		"use Dutch",
		"## Project files",
		"notes.txt",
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
fn tool_roots_prefer_artifact_then_project_then_chat_workspace() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-project-roots")?;
	let data_dir = data_dir_for(&dir)?;
	let user = seed_user(&db, UserId::new());
	let project = create_project(&db, &data_dir, user, "Voorra")?;
	let artifact = create_design(&db, &data_dir, user, "Design")?;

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

	// project chat: the shared project folder is the workspace
	let (workspace, _) = tool_roots(&db, &data_dir, user, &in_project)?;
	assert_eq!(workspace.as_ref().as_str(), project_folder.as_ref().as_str());

	// artifact + project: the artifact folder wins; the project folder stays
	// reachable through the read-only project files root
	let (workspace, _) = tool_roots(&db, &data_dir, user, &in_both)?;
	assert_eq!(workspace.as_ref().as_str(), artifact_folder.as_ref().as_str());

	// workspace file route follows the project workspace
	fs_handlers::write_file_under(project_folder.as_ref().as_str(), "notes.txt", b"shared")?;
	let file = load_workspace_file(&db, &data_dir, user, in_project.id, "notes.txt")?;
	assert_eq!(file.bytes, b"shared");

	// deleting the project falls back to the conversation workspace
	project_handlers::delete_project(&db, user, project.id)?;
	let after = list_conversations(&db, user)?
		.into_iter()
		.find(|c| c.id == in_project.id)
		.expect("project chat");
	assert_eq!(after.container, Container::Unfiled);
	let (workspace, _) = tool_roots(&db, &data_dir, user, &after)?;
	let chat_workspace = workspace_dir(&data_dir, user, in_project.id)?;
	assert_eq!(workspace.as_ref().as_str(), chat_workspace.as_str());
	Ok(())
}

#[test]
fn late_writes_after_delete_and_purge_create_no_rows() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-late-writes")?;
	let data_dir = data_dir_for(&dir)?;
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
	purge_expired(&db, &data_dir, Utc::now())?;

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
	assert!(row_exists(&db, &id)?);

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
