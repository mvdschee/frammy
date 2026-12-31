use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			chat::compaction::{
				COMPACTION_IDLE_THRESHOLD_SECS, CompactionContext, MIN_RETURNS,
				compact_conversation_now, context_window, conversation_compaction_status,
				get_compacted_history, hard_cap_check, recent_compactions, tick,
			},
			settings::{
				instance_settings::{load_context_window, resolve_task_model, update_settings},
				user_settings::update_user_settings,
			},
		},
		models::{
			auth::UserId,
			chat::{
				compaction::EstimatedTokens,
				conversations::{
					ChatRole, Container, Conversation, ConversationId, Message, Private, ToolCallId,
				},
			},
			config::DataDir,
			filesystem::SafePath,
			providers::keys::{Effort, ProviderId},
			settings::{AllowedModel, ContextWindow, InstanceSettings},
			user_settings::{BackgroundCompaction, LocalTasks, UserSettings},
		},
		prompts,
	},
	repository::{
		db::{Database, DbValue},
		schemas::{
			COMPACTIONS_INSERT, CONVERSATIONS_FIND_BY_ID, CONVERSATIONS_INSERT,
			CONVERSATIONS_LIST_COMPACTION_CANDIDATES, CONVERSATIONS_TOUCH, MESSAGES_INSERT,
		},
	},
	services::providers::{ChatContent, ChatMessage, ChatRole as ProviderChatRole},
	utils::{TestDir, seed_user},
};
use chrono::{Duration, Utc};
use std::{path::Path, sync::Arc};
use uuid::Uuid;

use super::{CompactionTier, estimate_tokens, normalize_json, note_return, recency_start};

/// SafePath pair the way config builds them, inside the temp data dir
fn temp_paths(dir: &Path) -> Result<(SafePath, SafePath)> {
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

/// Seeds a conversation row owned by `user`.
fn seed_conversation(db: &Database, id: &str, user: &UserId) -> Result<()> {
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
	Ok(())
}

/// Seeds one message row (role, content) and returns its id.
fn seed_message(db: &Database, conversation_id: &str, role: &str, content: &str) -> Result<String> {
	let owner = load_conversation(db, conversation_id)?.user_id;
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
			DbValue::Text(owner.to_string()),
		],
	)?;
	Ok(id)
}

fn open_db(name: &str) -> Result<(Database, TestDir)> {
	let dir = TestDir::named(name)?;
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
			&db,
			&Conversation::try_new(
				seed_user(&db, UserId::new()),
				None,
				provider,
				other,
				None,
				None,
				Container::Unfiled,
				Private::new(false),
			)?
		)?,
		None
	);
	Ok(())
}

#[test]
fn history_without_a_compaction_is_the_full_raw_list() -> Result<()> {
	let (db, dir) = open_db("frammy-compaction-test-history-full")?;
	let data_dir = DataDir::try_new(dir.path().to_str().unwrap())?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	seed_message(&db, &conversation_id, "user", "first")?;
	seed_message(&db, &conversation_id, "assistant", "second")?;
	seed_message(&db, &conversation_id, "user", "third")?;

	let conversation = ConversationId::parse(&conversation_id).expect("valid conversation id");
	let history = get_compacted_history(&db, &data_dir, user, conversation, None)?;
	assert_eq!(history.len(), 3);
	assert_eq!(text_of(&history[0]), "first");
	assert_eq!(text_of(&history[2]), "third");
	Ok(())
}

#[test]
fn history_with_a_compaction_is_summary_then_recency_window() -> Result<()> {
	let (db, dir) = open_db("frammy-compaction-test-history-compacted")?;
	let data_dir = DataDir::try_new(dir.path().to_str().unwrap())?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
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
			DbValue::Text(user.to_string()),
		],
	)?;

	let conversation = ConversationId::parse(&conversation_id).expect("valid conversation id");
	let history = get_compacted_history(&db, &data_dir, user, conversation, None)?;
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
	let data_dir = DataDir::try_new(dir.path().to_str().unwrap())?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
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
			DbValue::Text(user.to_string()),
		],
	)?;

	let conversation = ConversationId::parse(&conversation_id).expect("valid conversation id");
	let history = get_compacted_history(&db, &data_dir, user, conversation, None)?;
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

/// The owner of a seeded conversation (fixture lookup by id).
struct OwnerRow(UserId);

impl TryFrom<&rusqlite::Row<'_>> for OwnerRow {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		let raw: String = row.get(0)?;
		UserId::parse(&raw).map(Self).map_err(|e| Error::Database(e.to_string()))
	}
}

fn conversation_owner(db: &Database, id: &str) -> Result<UserId> {
	let found: Option<OwnerRow> = db.get_record(
		"SELECT user_id FROM conversations WHERE id = ?1",
		vec![DbValue::Text(id.to_string())],
	)?;
	Ok(found.ok_or_else(|| Error::Chat("seeded conversation missing".to_string()))?.0)
}

/// Loads the conversation row (the test mutates `updated_at` on it).
fn load_conversation(db: &Database, id: &str) -> Result<Conversation> {
	let owner = conversation_owner(db, id)?;
	db.get_record(
		CONVERSATIONS_FIND_BY_ID,
		vec![DbValue::Text(id.to_string()), DbValue::Text(owner.to_string())],
	)?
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
	seed_conversation(&db, &returned, &seed_user(&db, UserId::new()))?;
	seed_conversation(&db, &active, &seed_user(&db, UserId::new()))?;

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

#[tokio::test]
async fn tick_marks_evaluated_chats_so_the_next_tick_skips_them() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-tick-checked")?;
	seed_window(&db, TEST_WINDOW)?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	seed_message(&db, &conversation_id, "user", "hello")?;
	seed_message(&db, &conversation_id, "assistant", "hi")?;
	db.execute(
		"UPDATE conversations SET returns = ?1 WHERE id = ?2",
		vec![DbValue::Integer(MIN_RETURNS), DbValue::Text(conversation_id.clone())],
	)?;
	update_user_settings(
		&db,
		user,
		&UserSettings {
			background_compaction: BackgroundCompaction::new(true),
			..UserSettings::default()
		},
	)?;

	let db = Arc::new(db);
	let candidates = |db: &Database| -> Result<Vec<Conversation>> {
		db.get_records(
			CONVERSATIONS_LIST_COMPACTION_CANDIDATES,
			vec![
				DbValue::Text(
					(Utc::now() - Duration::seconds(COMPACTION_IDLE_THRESHOLD_SECS as i64 + 60))
						.to_rfc3339(),
				),
				DbValue::Integer(10),
				DbValue::Integer(MIN_RETURNS),
			],
		)
	};
	assert_eq!(candidates(&db)?.len(), 1);

	// Under the soft cap: the tick does nothing and records the state it
	// checked, so the next tick does not re-check it.
	tick(CompactionContext {
		db: db.clone(),
		local_models_url: None,
	})
	.await?;
	assert!(candidates(&db)?.is_empty());

	// New activity advances updated_at past the checked state: a candidate
	// again on the next stale pass.
	db.execute(
		CONVERSATIONS_TOUCH,
		vec![
			DbValue::Text(conversation_id.clone()),
			DbValue::Text((Utc::now() - Duration::hours(2)).to_rfc3339()),
			DbValue::Text(user.to_string()),
		],
	)?;
	assert_eq!(candidates(&db)?.len(), 1);
	Ok(())
}

// --- Manual compaction (compact now) ---

/// Saves an instance settings blob that gives the seeded conversation model
/// (`openrouter` / `openai/gpt-4o-mini`) a context window.
fn seed_window(db: &Database, window: u64) -> Result<()> {
	let settings: InstanceSettings = serde_json::from_str(&format!(
		r#"{{"providers":[{{"provider":"openrouter","enabled":true,"zero_retention":false,"models":["openai/gpt-4o-mini"],"context_windows":{{"openai/gpt-4o-mini":{window}}},"compaction_model":null,"default_model":null}}]}}"#
	))
	.map_err(|e| Error::Database(format!("settings json: {e}")))?;
	update_settings(db, &settings)
}

/// Saves an instance settings blob that makes the local provider ready for
/// the local-only run: enabled, with a compaction model (`llama3`). Openrouter
/// stays enabled too, because the test's fallback conversation runs there.
fn seed_local_ready(db: &Database) -> Result<()> {
	let settings: InstanceSettings = serde_json::from_str(
		r#"{"providers":[{"provider":"local","enabled":true,"zero_retention":true,"models":["llama3"],"compaction_model":"llama3","default_model":null},{"provider":"openrouter","enabled":true,"zero_retention":false,"models":["openai/gpt-4o-mini"],"compaction_model":null,"default_model":null}]}"#,
	)
	.map_err(|e| Error::Database(format!("settings json: {e}")))?;
	update_settings(db, &settings)
}

/// The COMPACTIONS_INSERT row with a fixed created_at.
fn seed_compaction(
	db: &Database,
	conversation_id: &str,
	covered_through: Option<&str>,
) -> Result<()> {
	let owner = load_conversation(db, conversation_id)?.user_id;
	db.execute(
		COMPACTIONS_INSERT,
		vec![
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text("GOAL: the test".to_string()),
			DbValue::Text("[]".to_string()),
			DbValue::Integer(100),
			DbValue::Integer(40),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			covered_through.map_or(DbValue::Null, |id| DbValue::Text(id.to_string())),
			DbValue::Text("2026-05-31T00:00:00+00:00".to_string()),
			DbValue::Text(owner.to_string()),
		],
	)?;
	Ok(())
}

/// A window of 32,768; the button shows at 50% of it = 16,384 tokens.
const TEST_WINDOW: u64 = 32_768;

#[tokio::test]
async fn status_suggests_only_past_the_button_ratio() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-status-ratio")?;
	seed_window(&db, TEST_WINDOW)?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	// 6 × 20,000 chars = 30,000 estimated tokens: past 50% of the 32,768
	// window (16,384).
	for _ in 0..6 {
		seed_message(&db, &conversation_id, "user", &"x".repeat(20_000))?;
	}

	let conversation = load_conversation(&db, &conversation_id)?;
	let status = conversation_compaction_status(&db, user, conversation.id)?;
	assert_eq!(status.context_window, Some(ContextWindow::try_new(TEST_WINDOW)?));
	assert!(status.suggested);

	// Below the ratio: 3 × 20,000 chars = 15,000 tokens.
	let small = Uuid::new_v4().to_string();
	seed_conversation(&db, &small, &user)?;
	for _ in 0..3 {
		seed_message(&db, &small, "user", &"x".repeat(20_000))?;
	}
	let small_conversation = load_conversation(&db, &small)?;
	let status = conversation_compaction_status(&db, user, small_conversation.id)?;
	assert!(!status.suggested);
	assert!(status.latest.is_none());

	// Another user's conversation reads as not found.
	assert!(matches!(
		conversation_compaction_status(&db, seed_user(&db, UserId::new()), conversation.id),
		Err(Error::NotFound(_))
	));
	Ok(())
}

#[tokio::test]
async fn status_hides_the_button_once_compacted() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-status-compacted")?;
	seed_window(&db, TEST_WINDOW)?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	let first = seed_message(&db, &conversation_id, "user", &"x".repeat(20_000))?;
	for _ in 0..3 {
		seed_message(&db, &conversation_id, "user", &"x".repeat(20_000))?;
	}

	// The row covers the first message: what the next send would carry is
	// summary + tail after it (3 × 5,000 + a few) — well under the ratio.
	seed_compaction(&db, &conversation_id, Some(&first))?;
	let conversation = load_conversation(&db, &conversation_id)?;
	let status = conversation_compaction_status(&db, user, conversation.id)?;
	assert_eq!(status.estimated_tokens.value(), 15_003);
	assert!(!status.suggested);
	assert!(status.latest.is_some());
	Ok(())
}

#[tokio::test]
async fn status_reports_no_window_without_a_saved_window() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-status-no-window")?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	seed_message(&db, &conversation_id, "user", &"x".repeat(20_000))?;

	let conversation = load_conversation(&db, &conversation_id)?;
	let status = conversation_compaction_status(&db, user, conversation.id)?;
	assert_eq!(status.context_window, None);
	assert!(!status.suggested);
	Ok(())
}

#[tokio::test]
async fn compact_now_returns_the_stored_row_when_nothing_is_new() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-compact-idempotent")?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	seed_message(&db, &conversation_id, "user", "first")?;
	seed_compaction(&db, &conversation_id, None)?;

	// The row is newer than the conversation: the run returns it without a
	// model call (no key is configured, so a provider call would fail).
	let conversation = load_conversation(&db, &conversation_id)?;
	let compaction = compact_conversation_now(Arc::new(db), None, user, conversation.id).await?;
	assert_eq!(compaction.summary.as_str(), "GOAL: the test");
	Ok(())
}

#[tokio::test]
async fn compact_now_requires_a_saved_context_window() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-compact-no-window")?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	seed_message(&db, &conversation_id, "user", "first")?;

	let conversation = load_conversation(&db, &conversation_id)?;
	assert!(matches!(
		compact_conversation_now(Arc::new(db), None, user, conversation.id).await,
		Err(Error::Chat(message)) if message.contains("no saved context window")
	));
	Ok(())
}

#[tokio::test]
async fn compact_now_refuses_when_the_recency_window_covers_everything() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-compact-nothing")?;
	seed_window(&db, TEST_WINDOW)?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	seed_message(&db, &conversation_id, "user", "first")?;
	seed_message(&db, &conversation_id, "assistant", "second")?;
	seed_message(&db, &conversation_id, "user", "third")?;

	// Three short messages: the 6-turn recency window covers everything, so
	// there is nothing older to summarize.
	let conversation = load_conversation(&db, &conversation_id)?;
	assert!(matches!(
		compact_conversation_now(Arc::new(db), None, user, conversation.id).await,
		Err(Error::Chat(message)) if message.contains("nothing older")
	));
	Ok(())
}

#[tokio::test]
async fn compact_now_skips_the_scheduler_gates() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-compact-bypass")?;
	seed_window(&db, TEST_WINDOW)?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	// 14 × 2,500 chars = 8,750 tokens: under the soft cap (9,830), zero
	// returns, background compaction never enabled — none of it may gate a
	// manual run. The 6-turn tail is 7,500 tokens, under its 8,192 window
	// share, so something older remains to summarize.
	for _ in 0..7 {
		seed_message(&db, &conversation_id, "user", &"x".repeat(2_500))?;
		seed_message(&db, &conversation_id, "assistant", &"y".repeat(2_500))?;
	}

	let conversation = load_conversation(&db, &conversation_id)?;
	// The run gets past every gate and fails where the test harness ends:
	// at the provider, which has no api key in this fresh database.
	assert!(matches!(
		compact_conversation_now(Arc::new(db), None, user, conversation.id).await,
		Err(Error::NotFound(message)) if message.contains("no api key configured for provider openrouter")
	));
	Ok(())
}

// --- Tiers (Path A quality, Path B fast) ---

#[test]
fn tiers_map_to_prompt_and_effort() -> Result<()> {
	// Fast is the live tier: terse prompt, minimum effort. Quality is the
	// background tier: full template, provider default.
	assert_eq!(CompactionTier::Fast.prompt(), prompts::COMPACTION_FAST);
	assert_eq!(CompactionTier::Quality.prompt(), prompts::COMPACTION_QUALITY);
	assert_eq!(CompactionTier::Fast.effort(), Some(Effort::Minimal));
	assert_eq!(CompactionTier::Quality.effort(), None);
	Ok(())
}

// --- The hard-cap gate (Path B trigger) ---

/// A window of 32,768 → hard cap 29,491 tokens (90% of the window).
#[tokio::test]
async fn hard_cap_passes_under_and_blocks_over_the_window() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-hard-cap")?;
	seed_window(&db, TEST_WINDOW)?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	// 3 × 5,000 chars = 3,750 estimated tokens: far under the hard cap.
	for _ in 0..3 {
		seed_message(&db, &conversation_id, "user", &"x".repeat(5_000))?;
	}
	let conversation = load_conversation(&db, &conversation_id)?;
	hard_cap_check(&db, &conversation, EstimatedTokens::new(100))?;

	// 3 × 20,000 chars = 15,000 tokens; a 15,000-token incoming message
	// pushes the would-send estimate over the cap — it counts.
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	for _ in 0..3 {
		seed_message(&db, &conversation_id, "user", &"x".repeat(20_000))?;
	}
	let conversation = load_conversation(&db, &conversation_id)?;
	assert!(matches!(
		hard_cap_check(&db, &conversation, EstimatedTokens::new(15_000)),
		Err(Error::ContextHardCap(message)) if message.contains("hard cap")
	));
	Ok(())
}

#[tokio::test]
async fn hard_cap_gate_needs_a_saved_window() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-hard-cap-no-window")?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	// No window saved for this model: compaction is disabled, no gate.
	for _ in 0..6 {
		seed_message(&db, &conversation_id, "user", &"x".repeat(20_000))?;
	}
	let conversation = load_conversation(&db, &conversation_id)?;
	hard_cap_check(&db, &conversation, EstimatedTokens::new(0))?;
	Ok(())
}

#[tokio::test]
async fn status_flags_the_hard_cap() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-status-hard-capped")?;
	seed_window(&db, TEST_WINDOW)?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	// 6 × 20,000 chars = 30,000 tokens: past the 20,893 hard cap.
	for _ in 0..6 {
		seed_message(&db, &conversation_id, "user", &"x".repeat(20_000))?;
	}
	let conversation = load_conversation(&db, &conversation_id)?;
	assert!(conversation_compaction_status(&db, user, conversation.id)?.hard_capped);

	// 3 × 5,000 chars = 3,750 tokens: under it.
	let small = Uuid::new_v4().to_string();
	seed_conversation(&db, &small, &user)?;
	for _ in 0..3 {
		seed_message(&db, &small, "user", &"x".repeat(5_000))?;
	}
	let small_conversation = load_conversation(&db, &small)?;
	assert!(!conversation_compaction_status(&db, user, small_conversation.id)?.hard_capped);
	Ok(())
}

// --- Local tasks (the account setting) ---

/// Turns the account's run-tasks-locally toggle on.
fn seed_local_tasks(db: &Database, user: UserId) -> Result<()> {
	let settings = UserSettings {
		local_tasks: LocalTasks::new(true),
		..UserSettings::default()
	};
	update_user_settings(db, user, &settings)
}

#[tokio::test]
async fn local_tasks_setting_picks_the_local_provider() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-local-setting")?;
	seed_local_ready(&db)?;
	let user = seed_user(&db, UserId::new());
	let provider = ProviderId::try_new("openrouter")?;
	let fallback = AllowedModel::try_new("openai/gpt-4o-mini")?;

	// Off (the default): the conversation's own provider and model.
	let (resolved, model) = resolve_task_model(&db, user, &provider, fallback.clone())?;
	assert_eq!(resolved, provider);
	assert_eq!(model, fallback);

	// On: always the local provider and its configured task model.
	seed_local_tasks(&db, user)?;
	let (resolved, model) = resolve_task_model(&db, user, &provider, fallback.clone())?;
	assert_eq!(resolved, ProviderId::try_new("local")?);
	assert_eq!(model, AllowedModel::try_new("llama3")?);
	Ok(())
}

#[tokio::test]
async fn local_tasks_require_a_local_task_model() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-local-unconfigured")?;
	seed_window(&db, TEST_WINDOW)?;
	let user = seed_user(&db, UserId::new());
	let conversation_id = Uuid::new_v4().to_string();
	seed_conversation(&db, &conversation_id, &user)?;
	// Enough history that the run gets past the "nothing older" check and
	// fails exactly at the forced-local model selection.
	for _ in 0..5 {
		seed_message(&db, &conversation_id, "user", &"x".repeat(5_000))?;
		seed_message(&db, &conversation_id, "assistant", &"y".repeat(5_000))?;
	}
	seed_local_tasks(&db, user)?;

	let conversation = load_conversation(&db, &conversation_id)?;
	// The "run tasks locally" choice has no fallback to a paid provider: an
	// unconfigured local provider fails the run instead.
	assert!(matches!(
		compact_conversation_now(Arc::new(db), None, user, conversation.id).await,
		Err(Error::Chat(message)) if message.contains("local tasks are on")
	));
	Ok(())
}

// --- Recent compaction runs (the settings status list) ---

#[tokio::test]
async fn recent_compactions_scope_to_the_user_and_list_newest_first() -> Result<()> {
	let (db, _dir) = open_db("frammy-compaction-test-recent")?;
	let user = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let mine = Uuid::new_v4().to_string();
	let other_chat = Uuid::new_v4().to_string();
	seed_conversation(&db, &mine, &user)?;
	seed_conversation(&db, &other_chat, &other)?;

	// Two runs on the account's chat, one on another user's: only the first
	// two may come back, and the last-inserted run reads first.
	seed_compaction(&db, &mine, None)?;
	seed_compaction(&db, &mine, None)?;
	seed_compaction(&db, &other_chat, None)?;

	let runs = recent_compactions(&db, user)?;
	assert_eq!(runs.len(), 2);
	assert!(runs.iter().all(|run| run.conversation_id.to_string() == mine));
	assert!(runs[0].created_at >= runs[1].created_at);

	// The other user sees only their own run.
	assert_eq!(recent_compactions(&db, other)?.len(), 1);
	Ok(())
}
