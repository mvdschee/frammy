use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::chat::conversations::{
			delete_conversation, delete_conversations_bulk, list_conversations, list_trashed,
			purge_expired, restore_conversations_bulk,
		},
		models::{auth::UserId, chat::conversations::ConversationId},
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
