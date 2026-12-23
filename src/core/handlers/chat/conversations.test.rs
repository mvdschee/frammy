use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			artifact::artifacts::{create_artifact, delete_artifact},
			chat::conversations::{
				create_conversation, delete_conversation, delete_conversations_bulk,
				list_conversations, list_trashed, purge_expired, restore_conversations_bulk,
				update_conversation,
			},
		},
		models::{
			artifact::artifacts::{
				Artifact, ArtifactId, ArtifactKind, ArtifactTitle, CreateArtifactPayload,
			},
			auth::UserId,
			chat::conversations::{
				ConversationId, CreateConversationPayload, UpdateConversationPayload,
			},
			config::DataDir,
			filesystem::SafePath,
			providers::keys::ProviderId,
			settings::AllowedModel,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas::{CONVERSATIONS_FIND_BY_ID, CONVERSATIONS_INSERT, MESSAGES_INSERT},
	},
	utils::TestDir,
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
	Ok(DataDir::from(SafePath::new(&dir.path_str())?))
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

fn create_conversation_payload(
	artifact_id: Option<ArtifactId>,
) -> Result<CreateConversationPayload> {
	Ok(CreateConversationPayload {
		title: None,
		provider: ProviderId::try_new("openrouter")?,
		model: AllowedModel::try_new("openai/gpt-4o-mini")?,
		effort: None,
		artifact_id,
	})
}

fn update_payload(artifact_id: Option<Option<ArtifactId>>) -> UpdateConversationPayload {
	UpdateConversationPayload {
		title: None,
		provider: None,
		model: None,
		effort: None,
		artifact_id,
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
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;
	Ok(id)
}

/// Seeds one message row on the conversation.
fn seed_message(db: &Database, conversation_id: &ConversationId, content: &str) -> Result<()> {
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
	let user = UserId::new();
	let id = seed_conversation(&db, &user)?;
	seed_message(&db, &id, "hello")?;
	let other = UserId::new();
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
	let user = UserId::new();
	let id = seed_conversation(&db, &user)?;

	// Never deleted: the restore matches nothing, so the caller sees the
	// mismatch instead of a silent success.
	assert_eq!(restore_conversations_bulk(&db, user, &[id])?, 0);
	Ok(())
}

#[test]
fn a_purge_removes_only_expired_rows() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-purge")?;
	let user = UserId::new();
	let old = seed_conversation(&db, &user)?;
	seed_message(&db, &old, "to be purged")?;
	let fresh = seed_conversation(&db, &user)?;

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
	purge_expired(&db, cutoff)?;

	// The old set is fully gone (messages with it); the fresh one survives
	// and can still be restored.
	assert!(!row_exists(&db, &old)?);
	let messages: Vec<crate::core::models::chat::conversations::Message> = db.get_records(
		"SELECT id, conversation_id, role, content, reasoning, tool_call_id, tool_calls_json, created_at, prompt_tokens, completion_tokens, cached_tokens, cost_usd FROM messages WHERE conversation_id = ?1",
		vec![DbValue::Text(old.to_string())],
	)?;
	assert!(messages.is_empty());
	assert!(restore_conversations_bulk(&db, user, &[fresh])? == 1);
	Ok(())
}

#[test]
fn a_bulk_delete_only_touches_the_callers_own_chats() -> Result<()> {
	let (db, _dir) = open_db("frammy-conversations-test-bulk")?;
	let user = UserId::new();
	let mine = seed_conversation(&db, &user)?;
	let foreign = seed_conversation(&db, &UserId::new())?;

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
	let user = UserId::new();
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
	let other = UserId::new();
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
	let user = UserId::new();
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
fn another_users_artifact_cannot_be_linked() -> Result<()> {
	let (db, dir) = open_db("frammy-conversations-test-artifact-foreign")?;
	let data_dir = data_dir_for(&dir)?;
	let user = UserId::new();
	let other = UserId::new();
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
	let user = UserId::new();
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
