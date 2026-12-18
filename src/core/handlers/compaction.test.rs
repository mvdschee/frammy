use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			compaction::{
				COMPACTION_IDLE_THRESHOLD_SECS, CompactionContext, context_window,
				get_compacted_history,
			},
			instance_settings::{load_context_window, update_settings},
		},
		models::{
			auth::UserId,
			chat::{ChatRole, Conversation, ConversationId, Message, ToolCallId},
			config::DataDir,
			filesystem::SafePath,
			providers::ProviderId,
			settings::{AllowedModel, ContextWindow, InstanceSettings},
		},
	},
	repository::{
		Database, DbValue,
		schemas::{
			COMPACTIONS_INSERT, CONVERSATIONS_FIND_BY_ID, CONVERSATIONS_INSERT, MESSAGES_INSERT,
		},
	},
	services::providers::{ChatContent, ChatMessage, ChatRole as ProviderChatRole},
	utils::TestDir,
};
use chrono::{Duration, Utc};
use std::sync::Arc;
use uuid::Uuid;

use super::{budget_tokens, estimate_tokens, normalize_json, note_return, recency_start};

/// SafePath pair the way config builds them, inside the temp data dir
fn temp_paths(dir: &std::path::Path) -> Result<(SafePath, SafePath)> {
	let dir_str = dir
		.to_str()
		.ok_or_else(|| Error::Config(format!("non-utf8 temp dir: {}", dir.display())))?;
	Ok((
		SafePath::new(&format!("{}/{}", dir_str, STORE_DB_FILE))?,
		SafePath::new(&format!("{}/{}", dir_str, STORE_KEY_FILE))?,
	))
}

/// A message's plain-text content (all test messages are plain text).
fn text_of(message: &ChatMessage) -> String {
	match &message.content {
		ChatContent::Text(text) => text.clone(),
		_ => panic!("test messages must be plain text"),
	}
}

#[test]
fn budget_floors_the_reserve_at_4k() -> Result<()> {
	// 20% of the window, floored at 4k, minus the overhead allowance.
	assert_eq!(budget_tokens(1_000_000).value(), 1_000_000 - 200_000 - 3_000);
	assert_eq!(budget_tokens(10_000).value(), 10_000 - 4_000 - 3_000);
	// A window smaller than reserve + allowance saturates to zero.
	assert_eq!(budget_tokens(5_000).value(), 0);
	Ok(())
}

#[test]
fn estimation_counts_content_only() -> Result<()> {
	let conversation = ConversationId::new();
	// "abcdefgh" = 8 chars → 2 tokens; the reasoning text is display-only
	// and must not count.
	let assistant =
		Message::try_new_assistant(conversation, "abcdefgh".to_string(), "wxyzwxyz".to_string())?;
	let user = Message::try_new_text(conversation, ChatRole::User, "abcd".to_string())?;
	let estimated = estimate_tokens(&[assistant, user]);
	assert_eq!(estimated.value(), 3);
	Ok(())
}

#[test]
fn estimation_counts_the_tool_call_json() -> Result<()> {
	let conversation = ConversationId::new();
	// 8 content chars + 18 JSON chars = 26 → 6 tokens; reasoning stays out.
	let assistant = Message::try_new_assistant_tool_calls(
		conversation,
		"abcdefgh".to_string(),
		"wxyzwxyz".to_string(),
		r#"[{"a":"12345678"}]"#.to_string(),
	)?;
	assert_eq!(estimate_tokens(&[assistant]).value(), 6);
	Ok(())
}

#[test]
fn recency_starts_at_a_turn_boundary() -> Result<()> {
	let conversation = ConversationId::new();
	let message = |role, content: &str| {
		Message::try_new_text(conversation, role, content.to_string()).unwrap()
	};
	let tool = Message::try_new_tool_response(
		conversation,
		ToolCallId::try_new("t1")?,
		"result".to_string(),
	)?;
	// user, assistant, tool result, user, assistant: the window must start
	// on a user turn, never inside a tool round.
	let messages = vec![
		message(ChatRole::User, "one"),
		message(ChatRole::Assistant, "two"),
		tool,
		message(ChatRole::User, "three"),
		message(ChatRole::Assistant, "four"),
	];
	// Two user turns back: the second user turn from the end (index 0 —
	// only two user turns exist).
	assert_eq!(recency_start(&messages, 2), 0);
	// One turn: the last user turn (index 3).
	assert_eq!(recency_start(&messages, 1), 3);
	// More turns than exist: everything.
	assert_eq!(recency_start(&messages, 10), 0);
	Ok(())
}

#[test]
fn json_peels_code_fences() {
	assert_eq!(normalize_json("{\"goal\":\"x\"}"), "{\"goal\":\"x\"}");
	assert_eq!(normalize_json("```json\n{\"goal\":\"x\"}\n```"), "{\"goal\":\"x\"}");
	assert_eq!(normalize_json("```\n{\"goal\":\"x\"}\n```"), "{\"goal\":\"x\"}");
	// Prose around the JSON is not rescued: the parse fails upstream.
	assert_eq!(normalize_json("Here you go: {\"goal\":\"x\"}"), "Here you go: {\"goal\":\"x\"}");
}

/// Seeds a conversation row.
fn seed_conversation(db: &Database, id: &str) -> Result<()> {
	db.execute(
		CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(String::new()),
			DbValue::Text("openrouter".to_string()),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;
	Ok(())
}

/// Seeds one message row (role, content) and returns its id.
fn seed_message(db: &Database, conversation_id: &str, role: &str, content: &str) -> Result<String> {
	let id = Uuid::new_v4().to_string();
	db.execute(
		MESSAGES_INSERT,
		vec![
			DbValue::Text(id.clone()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text(role.to_string()),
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
	Ok(id)
}

fn open_db(name: &str) -> Result<(Database, TestDir)> {
	let dir = TestDir::named(name).unwrap();
	let (db_path, key_path) = temp_paths(dir.path())?;
	Ok((Database::open(&db_path, &key_path)?, dir))
}

#[test]
fn context_window_is_read_from_the_saved_settings() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-saved-window")?;
	let settings: InstanceSettings = serde_json::from_str(
		r#"{"providers":[{"provider":"local","enabled":true,"zero_retention":true,"models":["llama3"],"context_windows":{"llama3":32768},"compaction_model":null,"default_model":null}]}"#,
	)
	.map_err(|e| Error::Database(format!("settings json: {e}")))?;
	update_settings(&db, &settings)?;

	// The map survives the settings round-trip: keys are model ids.
	let stored = serde_json::to_string(&settings)
		.map_err(|e| Error::Database(format!("settings json: {e}")))?;
	let reloaded: InstanceSettings = serde_json::from_str(&stored)
		.map_err(|e| Error::Database(format!("settings json: {e}")))?;
	let provider = ProviderId::try_new("local")?;
	let model = AllowedModel::try_new("llama3")?;
	assert_eq!(
		reloaded.providers[0].context_windows.get(&model),
		Some(&ContextWindow::try_new(32768)?)
	);

	// Compaction reads it without asking the provider; a miss stays None.
	assert_eq!(load_context_window(&db, &provider, &model)?.map(ContextWindow::value), Some(32768));
	let other = AllowedModel::try_new("other")?;
	assert_eq!(load_context_window(&db, &provider, &other)?, None);
	assert_eq!(
		context_window(
			&CompactionContext {
				db: Arc::new(db),
				local_models_url: None
			},
			&Conversation::try_new(UserId::new(), None, provider, other, None)?
		)?,
		None
	);
	Ok(())
}

#[test]
fn history_without_a_compaction_is_the_full_raw_list() -> Result<()> {
	let (db, dir) = open_db("frammy-compaction-test-history-full")?;
	let data_dir = DataDir::from(SafePath::new(dir.path().to_str().unwrap())?);
	let user = UserId::new();
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id)?;
	seed_message(&db, &conversation_id, "user", "first")?;
	seed_message(&db, &conversation_id, "assistant", "second")?;
	seed_message(&db, &conversation_id, "user", "third")?;

	let conversation = ConversationId::parse(&conversation_id).expect("valid conversation id");
	let history = get_compacted_history(&db, &data_dir, user, conversation)?;
	assert_eq!(history.len(), 3);
	assert_eq!(text_of(&history[0]), "first");
	assert_eq!(text_of(&history[2]), "third");
	Ok(())
}

#[test]
fn history_with_a_compaction_is_summary_then_recency_window() -> Result<()> {
	let (db, dir) = open_db("frammy-compaction-test-history-compacted")?;
	let data_dir = DataDir::from(SafePath::new(dir.path().to_str().unwrap())?);
	let user = UserId::new();
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id)?;
	seed_message(&db, &conversation_id, "user", "first")?;
	seed_message(&db, &conversation_id, "assistant", "second")?;
	seed_message(&db, &conversation_id, "user", "third")?;

	db.execute(
		COMPACTIONS_INSERT,
		vec![
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(conversation_id.clone()),
			DbValue::Text("GOAL: the test\nANCHORS: keep me".to_string()),
			DbValue::Text(
				r#"[{"kind":"decision","text":"chose sqlite","message_ref":null}]"#.to_string(),
			),
			DbValue::Integer(100),
			DbValue::Integer(40),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Text("2026-05-31T00:00:00+00:00".to_string()),
		],
	)?;

	let conversation = ConversationId::parse(&conversation_id).expect("valid conversation id");
	let history = get_compacted_history(&db, &data_dir, user, conversation)?;
	// Summary system message first, verbatim recency window after.
	assert_eq!(history.len(), 4);
	assert_eq!(history[0].role, ProviderChatRole::System);
	let summary_text = text_of(&history[0]);
	assert!(summary_text.contains("Earlier conversation (compacted)"));
	assert!(summary_text.contains("GOAL: the test"));
	assert!(summary_text.contains("ANCHORS: keep me"));
	assert!(summary_text.contains("decision: chose sqlite"));
	assert_eq!(text_of(&history[1]), "first");
	assert_eq!(text_of(&history[3]), "third");
	Ok(())
}

#[test]
fn history_window_never_reaches_back_into_the_summarized_range() -> Result<()> {
	let (db, dir) = open_db("frammy-compaction-test-history-clamped")?;
	let data_dir = DataDir::from(SafePath::new(dir.path().to_str().unwrap())?);
	let user = UserId::new();
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id)?;
	let first = seed_message(&db, &conversation_id, "user", "first")?;
	seed_message(&db, &conversation_id, "assistant", "second")?;
	seed_message(&db, &conversation_id, "user", "third")?;

	// The run-time window was shrunk to cover everything but the last turn:
	// `covered_through` records that, and send time must clamp to it even
	// though the plain 6-turn window would reach back to the first message.
	db.execute(
		COMPACTIONS_INSERT,
		vec![
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(conversation_id.clone()),
			DbValue::Text("GOAL: the test".to_string()),
			DbValue::Text("[]".to_string()),
			DbValue::Integer(100),
			DbValue::Integer(40),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Text(first.clone()),
			DbValue::Text("2026-05-31T00:00:00+00:00".to_string()),
		],
	)?;

	let conversation = ConversationId::parse(&conversation_id).expect("valid conversation id");
	let history = get_compacted_history(&db, &data_dir, user, conversation)?;
	// Summary plus the two messages after the covered one — "first" is
	// inside the summary and must not be sent verbatim again.
	assert_eq!(history.len(), 3);
	assert_eq!(history[0].role, ProviderChatRole::System);
	assert_eq!(text_of(&history[1]), "second");
	assert_eq!(text_of(&history[2]), "third");
	Ok(())
}

/// The `returns` column of one conversation.
struct Returns(i64);

impl TryFrom<&rusqlite::Row<'_>> for Returns {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Self(row.get(0)?))
	}
}

/// Loads the conversation row (the test mutates `updated_at` on it).
fn load_conversation(db: &Database, id: &str) -> Result<Conversation> {
	db.get_record(CONVERSATIONS_FIND_BY_ID, vec![DbValue::Text(id.to_string())])?
		.ok_or_else(|| Error::Chat("seeded conversation missing".to_string()))
}

fn returns_of(db: &Database, id: &str) -> Result<i64> {
	let returns: Option<Returns> = db.get_record(
		"SELECT returns FROM conversations WHERE id = ?1",
		vec![DbValue::Text(id.to_string())],
	)?;
	Ok(returns.ok_or_else(|| Error::Chat("seeded conversation missing".to_string()))?.0)
}

#[test]
fn a_send_after_the_idle_threshold_counts_a_return() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-returns")?;
	let returned = Uuid::new_v4().to_string();
	let active = Uuid::new_v4().to_string();
	seed_conversation(&db, &returned)?;
	seed_conversation(&db, &active)?;

	// Idle longer than the threshold: the send is a return.
	let mut conversation = load_conversation(&db, &returned)?;
	conversation.updated_at =
		Utc::now() - Duration::seconds((COMPACTION_IDLE_THRESHOLD_SECS + 60) as i64);
	note_return(&db, &conversation)?;
	assert_eq!(returns_of(&db, &returned)?, 1);

	// Active within the threshold: not a return.
	let mut conversation = load_conversation(&db, &active)?;
	conversation.updated_at = Utc::now() - Duration::seconds(60);
	note_return(&db, &conversation)?;
	assert_eq!(returns_of(&db, &active)?, 0);

	// One gap, one count: a send inside the same session does not add again.
	let mut conversation = load_conversation(&db, &returned)?;
	conversation.updated_at = Utc::now();
	note_return(&db, &conversation)?;
	assert_eq!(returns_of(&db, &returned)?, 1);
	Ok(())
}
