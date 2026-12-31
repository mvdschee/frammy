use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::models::{
		artifact::artifacts::ArtifactId,
		auth::UserId,
		chat::{
			conversations::{ChatMessageId, ChatRole, ConversationId},
			groups::GroupId,
			search::{ArtifactOnly, ChatReadLimit, ChatSearchQuery, READ_MAX_LIMIT},
		},
		filesystem::SafePath,
		project::projects::ProjectId,
	},
	repository::{
		db::{Database, DbValue},
		schemas::{
			ARTIFACTS_INSERT, CHAT_GROUPS_INSERT, COMPACTIONS_INSERT, CONVERSATIONS_INSERT,
			CONVERSATIONS_SOFT_DELETE, MESSAGES_INSERT, PROJECTS_INSERT,
		},
	},
	utils::{TestDir, seed_user},
};
use uuid::Uuid;

use super::{
	CHAT_READ_BODY_MAX_CHARS, CHAT_SEARCH_MAX_RESULTS, read_conversation, search_conversations,
};

fn open_db(name: &str) -> Result<(Database, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	Ok((db, dir))
}

fn insert_message(
	db: &Database,
	user: UserId,
	conversation_id: ConversationId,
	role: ChatRole,
	content: &str,
	tool_calls_json: Option<&str>,
	created_at: &str,
) -> Result<ChatMessageId> {
	let id = ChatMessageId::new();
	let tool_call_id = if role == ChatRole::Tool {
		Some("call-1".to_string())
	} else {
		None
	};
	db.execute(
		MESSAGES_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text(role.as_str().to_string()),
			DbValue::Text(content.to_string()),
			DbValue::Text(String::new()),
			DbValue::from_option_text(tool_call_id),
			DbValue::from_option_text(tool_calls_json.map(|s| s.to_string())),
			DbValue::Text(created_at.to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(user.to_string()),
		],
	)?;
	Ok(id)
}

fn seed_conversation(
	db: &Database,
	user: UserId,
	title: &str,
	artifact_id: Option<ArtifactId>,
	updated_at: &str,
	last_response: Option<&str>,
) -> Result<ConversationId> {
	seed_filed_conversation(
		db,
		user,
		title,
		artifact_id,
		None,
		None,
		updated_at,
		last_response,
		false,
	)
}

#[allow(clippy::too_many_arguments)]
fn seed_filed_conversation(
	db: &Database,
	user: UserId,
	title: &str,
	artifact_id: Option<ArtifactId>,
	project_id: Option<ProjectId>,
	group_id: Option<GroupId>,
	updated_at: &str,
	last_response: Option<&str>,
	private: bool,
) -> Result<ConversationId> {
	let id = ConversationId::new();
	db.execute(
		CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text(title.to_string()),
			DbValue::Text("openrouter".to_string()),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::from_option_text(artifact_id.map(|a| a.to_string())),
			DbValue::from_option_text(group_id.map(|g| g.to_string())),
			DbValue::from_option_text(project_id.map(|p| p.to_string())),
			DbValue::Integer(private as i64),
			DbValue::Text(updated_at.to_string()),
			DbValue::Text(updated_at.to_string()),
		],
	)?;
	if let Some(response) = last_response {
		insert_message(db, user, id, ChatRole::Assistant, response, None, updated_at)?;
	}
	Ok(id)
}

fn seed_compaction(
	db: &Database,
	user: UserId,
	conversation_id: ConversationId,
	summary: &str,
) -> Result<()> {
	db.execute(
		COMPACTIONS_INSERT,
		vec![
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text(summary.to_string()),
			DbValue::Text("[]".to_string()),
			DbValue::Integer(100),
			DbValue::Integer(10),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text(user.to_string()),
		],
	)?;
	Ok(())
}

fn seed_artifact(db: &Database, user: UserId, id: ArtifactId) -> Result<()> {
	db.execute(
		ARTIFACTS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text("Design".to_string()),
			DbValue::Text("design".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;
	Ok(())
}

fn seed_group(db: &Database, user: UserId, id: GroupId) -> Result<()> {
	db.execute(
		CHAT_GROUPS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text("Group".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;
	Ok(())
}

fn seed_project(db: &Database, user: UserId, id: ProjectId) -> Result<()> {
	db.execute(
		PROJECTS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text("Project".to_string()),
			DbValue::Text(String::new()),
			DbValue::Text(String::new()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;
	Ok(())
}

#[test]
fn search_scopes_to_the_owner_and_excludes_deleted_chats() -> Result<()> {
	let (db, _dir) = open_db("frammy-cross-chat-test-scope")?;
	let alice = seed_user(&db, UserId::new());
	let bob = seed_user(&db, UserId::new());

	let alice_live = seed_conversation(
		&db,
		alice,
		"Ocean palette",
		None,
		"2026-05-30T10:00:00+00:00",
		Some("picked deep blue"),
	)?;
	let alice_deleted = seed_conversation(
		&db,
		alice,
		"Ocean palette old",
		None,
		"2026-05-30T11:00:00+00:00",
		Some("old blue"),
	)?;
	let bob_live = seed_conversation(
		&db,
		bob,
		"Ocean palette for Bob",
		None,
		"2026-05-30T12:00:00+00:00",
		Some("bob blue"),
	)?;
	db.execute(
		CONVERSATIONS_SOFT_DELETE,
		vec![
			DbValue::Text(alice_deleted.to_string()),
			DbValue::Text("2026-05-31T00:00:00+00:00".to_string()),
			DbValue::Text(alice.to_string()),
		],
	)?;

	let query = ChatSearchQuery::try_new("ocean")?;
	let results =
		search_conversations(&db, alice, None, None, None, &query, ArtifactOnly::new(false))?;
	assert_eq!(results.len(), 1);
	assert_eq!(results[0].id, alice_live);
	assert_eq!(results[0].snippet.to_string(), "picked deep blue");

	let results =
		search_conversations(&db, bob, None, None, None, &query, ArtifactOnly::new(false))?;
	assert_eq!(results.len(), 1);
	assert_eq!(results[0].id, bob_live);
	Ok(())
}

#[test]
fn search_prefers_the_current_artifact_and_honours_artifact_only() -> Result<()> {
	let (db, _dir) = open_db("frammy-cross-chat-test-artifact")?;
	let user = seed_user(&db, UserId::new());
	let current = ArtifactId::new();
	let other = ArtifactId::new();
	seed_artifact(&db, user, current)?;
	seed_artifact(&db, user, other)?;

	let plain_newest = seed_conversation(
		&db,
		user,
		"Garden layout",
		None,
		"2026-06-03T00:00:00+00:00",
		Some("plain"),
	)?;
	let other_linked = seed_conversation(
		&db,
		user,
		"Garden layout",
		Some(other),
		"2026-06-01T00:00:00+00:00",
		Some("other"),
	)?;
	let current_linked = seed_conversation(
		&db,
		user,
		"Garden layout",
		Some(current),
		"2026-05-31T00:00:00+00:00",
		Some("current"),
	)?;

	let query = ChatSearchQuery::try_new("garden")?;
	let results = search_conversations(
		&db,
		user,
		Some(current),
		None,
		None,
		&query,
		ArtifactOnly::new(false),
	)?;
	assert_eq!(
		results.iter().map(|r| r.id).collect::<Vec<_>>(),
		vec![current_linked, plain_newest, other_linked]
	);

	let only = search_conversations(
		&db,
		user,
		Some(current),
		None,
		None,
		&query,
		ArtifactOnly::new(true),
	)?;
	assert_eq!(only.len(), 1);
	assert_eq!(only[0].id, current_linked);

	// artifact_only has nothing to narrow to in a plain chat
	let err = search_conversations(&db, user, None, None, None, &query, ArtifactOnly::new(true));
	assert!(matches!(err, Err(Error::Chat(_))));
	Ok(())
}

#[test]
fn search_prefers_the_current_project_and_group() -> Result<()> {
	let (db, _dir) = open_db("frammy-cross-chat-test-filing")?;
	let user = seed_user(&db, UserId::new());
	let project = ProjectId::new();
	let other_project = ProjectId::new();
	let group = GroupId::new();
	seed_project(&db, user, project)?;
	seed_project(&db, user, other_project)?;
	seed_group(&db, user, group)?;

	let plain_newest = seed_filed_conversation(
		&db,
		user,
		"Kitchen shelf",
		None,
		None,
		None,
		"2026-06-04T00:00:00+00:00",
		Some("plain"),
		false,
	)?;
	let group_chat = seed_filed_conversation(
		&db,
		user,
		"Kitchen shelf",
		None,
		None,
		Some(group),
		"2026-06-03T00:00:00+00:00",
		Some("group"),
		false,
	)?;
	let other_project_chat = seed_filed_conversation(
		&db,
		user,
		"Kitchen shelf",
		None,
		Some(other_project),
		None,
		"2026-06-02T00:00:00+00:00",
		Some("other project"),
		false,
	)?;
	let project_chat = seed_filed_conversation(
		&db,
		user,
		"Kitchen shelf",
		None,
		Some(project),
		None,
		"2026-05-31T00:00:00+00:00",
		Some("project"),
		false,
	)?;

	let query = ChatSearchQuery::try_new("kitchen")?;
	// current project: same-project chat first, then recency (no group match)
	let results = search_conversations(
		&db,
		user,
		None,
		Some(project),
		None,
		&query,
		ArtifactOnly::new(false),
	)?;
	assert_eq!(
		results.iter().map(|r| r.id).collect::<Vec<_>>(),
		vec![project_chat, plain_newest, group_chat, other_project_chat]
	);
	// current group: same-group chat first, then recency
	let results =
		search_conversations(&db, user, None, None, Some(group), &query, ArtifactOnly::new(false))?;
	assert_eq!(
		results.iter().map(|r| r.id).collect::<Vec<_>>(),
		vec![group_chat, plain_newest, other_project_chat, project_chat]
	);
	Ok(())
}

#[test]
fn search_matches_last_responses_escapes_wildcards_and_caps_results() -> Result<()> {
	let (db, _dir) = open_db("frammy-cross-chat-test-caps")?;
	let user = seed_user(&db, UserId::new());
	for i in 0..CHAT_SEARCH_MAX_RESULTS + 2 {
		seed_conversation(
			&db,
			user,
			&format!("Chat {i}"),
			None,
			&format!("2026-05-30T10:00:{i:02}+00:00"),
			Some("celestial pattern"),
		)?;
	}

	let query = ChatSearchQuery::try_new("celestial")?;
	let results =
		search_conversations(&db, user, None, None, None, &query, ArtifactOnly::new(false))?;
	assert_eq!(results.len(), CHAT_SEARCH_MAX_RESULTS);
	assert!(results.iter().all(|r| r.snippet.to_string() == "celestial pattern"));

	// LIKE wildcards in the query are literal, not wildcards
	seed_conversation(&db, user, "100% done", None, "2026-06-01T00:00:00+00:00", None)?;
	seed_conversation(&db, user, "1000 done", None, "2026-06-01T00:00:00+00:00", None)?;
	let query = ChatSearchQuery::try_new("100%")?;
	let results =
		search_conversations(&db, user, None, None, None, &query, ArtifactOnly::new(false))?;
	assert_eq!(results.len(), 1);
	assert_eq!(results[0].title.as_ref().map(|t| t.to_string()).as_deref(), Some("100% done"));

	// query and read-limit bounds
	assert!(ChatSearchQuery::try_new("   ").is_err());
	assert!(ChatSearchQuery::try_new(&"x".repeat(201)).is_err());
	assert!(ChatReadLimit::try_new(0).is_err());
	assert!(ChatReadLimit::try_new(READ_MAX_LIMIT + 1).is_err());
	Ok(())
}

#[test]
fn read_returns_summary_recent_messages_and_keeps_tool_names_only() -> Result<()> {
	let (db, _dir) = open_db("frammy-cross-chat-test-read")?;
	let user = seed_user(&db, UserId::new());
	let conversation =
		seed_conversation(&db, user, "Hero section", None, "2026-06-01T00:00:00+00:00", None)?;
	seed_compaction(&db, user, conversation, "GOAL: make the hero clean")?;

	insert_message(
		&db,
		user,
		conversation,
		ChatRole::User,
		"oldest message",
		None,
		"2026-06-01T00:00:01+00:00",
	)?;
	insert_message(
		&db,
		user,
		conversation,
		ChatRole::Assistant,
		"second message",
		None,
		"2026-06-01T00:00:02+00:00",
	)?;
	let long_message = "u".repeat(CHAT_READ_BODY_MAX_CHARS + 100);
	insert_message(
		&db,
		user,
		conversation,
		ChatRole::User,
		&long_message,
		None,
		"2026-06-01T00:00:03+00:00",
	)?;
	insert_message(
		&db,
		user,
		conversation,
		ChatRole::Assistant,
		"",
		Some(
			r#"[{"id":"call-1","name":"write_file","arguments_json":"{\"path\":\"ARG_SHOULD_NOT_LEAK\"}"}]"#,
		),
		"2026-06-01T00:00:04+00:00",
	)?;
	insert_message(
		&db,
		user,
		conversation,
		ChatRole::Tool,
		"wrote file",
		None,
		"2026-06-01T00:00:05+00:00",
	)?;

	// summary plus only the most recent messages for the requested limit
	let transcript = read_conversation(&db, user, conversation, ChatReadLimit::try_new(2)?)?;
	assert!(transcript.contains("Hero section"));
	assert!(transcript.contains("compacted"));
	assert!(transcript.contains("GOAL: make the hero clean"));
	assert!(transcript.contains("last 2 of 5"));
	assert!(transcript.contains("[assistant tools] write_file"));
	assert!(transcript.contains("wrote file"));
	assert!(!transcript.contains("ARG_SHOULD_NOT_LEAK"));
	assert!(!transcript.contains("second message"));
	assert!(!transcript.contains("oldest message"));

	// long bodies are truncated at the cap
	let transcript = read_conversation(&db, user, conversation, ChatReadLimit::try_new(5)?)?;
	assert!(transcript.contains("characters truncated"));
	assert!(!transcript.contains(&long_message));
	Ok(())
}

#[test]
fn read_enforces_ownership_and_excludes_deleted_chats() -> Result<()> {
	let (db, _dir) = open_db("frammy-cross-chat-test-read-scope")?;
	let alice = seed_user(&db, UserId::new());
	let bob = seed_user(&db, UserId::new());
	let conversation =
		seed_conversation(&db, alice, "Private", None, "2026-06-01T00:00:00+00:00", None)?;
	let limit = ChatReadLimit::try_new(5)?;

	let err = read_conversation(&db, bob, conversation, limit);
	assert!(matches!(err, Err(Error::NotFound(_))));

	db.execute(
		CONVERSATIONS_SOFT_DELETE,
		vec![
			DbValue::Text(conversation.to_string()),
			DbValue::Text("2026-06-02T00:00:00+00:00".to_string()),
			DbValue::Text(alice.to_string()),
		],
	)?;
	let err = read_conversation(&db, alice, conversation, limit);
	assert!(matches!(err, Err(Error::NotFound(_))));
	Ok(())
}

#[test]
fn search_skips_private_conversations() -> Result<()> {
	let (db, _dir) = open_db("frammy-cross-chat-test-private")?;
	let user = seed_user(&db, UserId::new());

	let live = seed_filed_conversation(
		&db,
		user,
		"Ocean palette",
		None,
		None,
		None,
		"2026-05-30T10:00:00+00:00",
		Some("picked deep blue"),
		false,
	)?;
	let _hidden = seed_filed_conversation(
		&db,
		user,
		"Ocean palette secret",
		None,
		None,
		None,
		"2026-05-30T11:00:00+00:00",
		Some("secret deep blue"),
		true,
	)?;

	// the private chat never appears in cross-chat search
	let query = ChatSearchQuery::try_new("ocean")?;
	let results =
		search_conversations(&db, user, None, None, None, &query, ArtifactOnly::new(false))?;
	assert_eq!(results.len(), 1);
	assert_eq!(results[0].id, live);
	Ok(())
}
