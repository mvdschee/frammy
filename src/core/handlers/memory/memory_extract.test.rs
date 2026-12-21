use super::*;
use crate::{
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::models::{auth::UserId, chat::conversations::ChatRole, filesystem::SafePath},
	repository::schemas::MEMORY_RUNS_GET,
	utils::TestDir,
};
use chrono::Duration;

// --- is_due ---

fn run_now() -> MemoryRun {
	MemoryRun {
		last_success_at: None,
		last_attempt_at: Utc::now(),
		last_error: None,
	}
}

#[test]
fn first_run_is_due() {
	assert!(is_due(Utc::now(), None, Duration::seconds(RETRY_AFTER_FAILURE_SECS as i64)));
}

#[test]
fn attempt_inside_the_day_is_not_due() {
	let run = run_now();
	assert!(!is_due(Utc::now(), Some(&run), Duration::seconds(RETRY_AFTER_FAILURE_SECS as i64)));
}

#[test]
fn failed_run_retries_the_next_day() {
	let mut run = run_now();
	run.last_attempt_at = Utc::now() - Duration::seconds((RETRY_AFTER_FAILURE_SECS + 1) as i64);
	// never succeeded: due
	assert!(is_due(Utc::now(), Some(&run), Duration::seconds(RETRY_AFTER_FAILURE_SECS as i64)));
}

#[test]
fn fresh_success_within_the_cadence_is_not_due() {
	let cadence = Duration::seconds(PAID_CADENCE_SECS as i64);
	let mut run = run_now();
	run.last_attempt_at = Utc::now() - Duration::seconds((RETRY_AFTER_FAILURE_SECS + 1) as i64);
	run.last_success_at = Some(Utc::now() - cadence - Duration::minutes(1));
	assert!(is_due(Utc::now(), Some(&run), cadence));

	// the same window, success inside the cadence: not due
	run.last_success_at = Some(Utc::now() - cadence + Duration::minutes(1));
	assert!(!is_due(Utc::now(), Some(&run), cadence));
}

// --- cadence_for ---

#[test]
fn local_runs_daily_paid_every_few_days() {
	let local =
		crate::core::models::providers::keys::ProviderId::try_new(LOCAL_PROVIDER_ID).unwrap();
	let paid = crate::core::models::providers::keys::ProviderId::try_new("openrouter").unwrap();
	assert_eq!(cadence_for(&local), Duration::seconds(RETRY_AFTER_FAILURE_SECS as i64));
	assert_eq!(cadence_for(&paid), Duration::seconds(PAID_CADENCE_SECS as i64));
}

// --- messages_after_cursor ---

fn message(id: &str, created_at: DateTime<Utc>) -> Message {
	let mut message =
		Message::try_new_text(ConversationId::new(), ChatRole::User, format!("content {id}"))
			.unwrap();
	message.id = crate::core::models::chat::conversations::ChatMessageId::parse(id).unwrap();
	message.created_at = created_at;
	message
}

#[test]
fn cursor_skips_up_to_and_including_itself() {
	let base = Utc::now();
	// two messages share the cursor's created_at: the earlier one (by row
	// order) must not slip through
	let all = vec![
		message("00000000-0000-0000-0000-000000000001", base),
		message("00000000-0000-0000-0000-000000000002", base),
		message("00000000-0000-0000-0000-000000000003", base + Duration::seconds(1)),
	];
	let cursor = MemoryProgress {
		conversation_id: ConversationId::new(),
		user_id: UserId::new(),
		last_message_id: crate::core::models::chat::conversations::ChatMessageId::parse(
			"00000000-0000-0000-0000-000000000002",
		)
		.unwrap(),
		last_message_created_at: base,
		updated_at: base,
	};
	let after = messages_after_cursor(all, Some(&cursor));
	assert_eq!(after.len(), 1);
	assert_eq!(after[0].id.to_string(), "00000000-0000-0000-0000-000000000003");
}

#[test]
fn no_cursor_means_everything_is_new() {
	let all = vec![message("00000000-0000-0000-0000-000000000001", Utc::now())];
	assert_eq!(messages_after_cursor(all, None).len(), 1);
}

#[test]
fn missing_cursor_message_falls_back_to_created_at() {
	let base = Utc::now();
	let all = vec![
		message("00000000-0000-0000-0000-000000000001", base),
		message("00000000-0000-0000-0000-000000000002", base + Duration::seconds(5)),
	];
	// the cursor points at a message that is no longer in the list
	let cursor = MemoryProgress {
		conversation_id: ConversationId::new(),
		user_id: UserId::new(),
		last_message_id: crate::core::models::chat::conversations::ChatMessageId::parse(
			"00000000-0000-0000-0000-000000000099",
		)
		.unwrap(),
		last_message_created_at: base,
		updated_at: base,
	};
	let after = messages_after_cursor(all, Some(&cursor));
	assert_eq!(after.len(), 1);
	assert_eq!(after[0].id.to_string(), "00000000-0000-0000-0000-000000000002");
}

// --- the memory tools ---

/// A tool call as the model would send it.
fn tool_call(name: &str, arguments_json: &str) -> ToolCall {
	ToolCall {
		id: "call_1".to_string(),
		name: name.to_string(),
		arguments_json: arguments_json.to_string(),
	}
}

/// An empty memory tree inside the temp dir.
fn memories_root(dir: &std::path::Path) -> Result<SafePath> {
	SafePath::new(&format!("{}/memories", dir.display()))
}

#[test]
fn the_memory_tools_are_exactly_read_save_delete() {
	let names: Vec<String> = chat_tools::memory_tools().into_iter().map(|tool| tool.name).collect();
	assert_eq!(names, ["read_memory", "save_memory", "delete_memory"]);
}

#[tokio::test]
async fn memory_tools_write_read_and_delete() -> Result<()> {
	let dir = TestDir::named("frammy-memory-tools")?;
	let root = memories_root(dir.path())?;
	let mut writes = 0usize;

	let saved = run_memory_tool(
		&root,
		&tool_call(
			"save_memory",
			r#"{"path":"people/jane.md","content":"---\nname: jane\n---\n- note"}"#,
		),
		&mut writes,
	)
	.await;
	assert!(saved.starts_with("saved memory people/jane.md"), "{saved}");
	assert_eq!(writes, 1);

	let read = run_memory_tool(
		&root,
		&tool_call("read_memory", r#"{"path":"people/jane.md"}"#),
		&mut writes,
	)
	.await;
	assert!(read.ends_with("- note"), "{read}");
	// reading is not a write
	assert_eq!(writes, 1);

	// only the memory tools exist here: a workspace tool is refused
	let refused = run_memory_tool(
		&root,
		&tool_call("write_file", r#"{"path":"notes.md","content":"x"}"#),
		&mut writes,
	)
	.await;
	assert!(refused.starts_with("tool error:"), "{refused}");

	let deleted = run_memory_tool(
		&root,
		&tool_call("delete_memory", r#"{"path":"people/jane.md"}"#),
		&mut writes,
	)
	.await;
	assert!(deleted.starts_with("deleted memory"), "{deleted}");
	assert_eq!(writes, 2);
	Ok(())
}

#[tokio::test]
async fn writes_past_the_budget_are_refused() -> Result<()> {
	let dir = TestDir::named("frammy-memory-write-budget")?;
	let root = memories_root(dir.path())?;
	let mut writes = MAX_WRITES_PER_RUN;

	let refused = run_memory_tool(
		&root,
		&tool_call("save_memory", r#"{"path":"people/jane.md","content":"- note"}"#),
		&mut writes,
	)
	.await;
	assert!(refused.starts_with("tool error:"), "{refused}");
	assert_eq!(writes, MAX_WRITES_PER_RUN);
	Ok(())
}

// --- run bookkeeping against the real store ---

#[test]
fn success_and_failure_bookkeeping_round_trip() -> Result<()> {
	let dir = TestDir::named("frammy-memory-run-bookkeeping")?;
	let db = test_db(dir.path())?;

	let user_id = UserId::new();

	// no run yet
	let status = last_run(&db, user_id)?;
	assert!(status.last_attempt_at.is_none());

	// a failure keeps no success but records the attempt and the reason
	record_failure(&db, user_id, None, "the model was unreachable")?;
	let status = last_run(&db, user_id)?;
	assert!(status.last_success_at.is_none());
	assert!(status.last_attempt_at.is_some());
	assert_eq!(status.last_error.as_deref(), Some("the model was unreachable"));

	// a success records the time and clears the error
	record_success(&db, user_id)?;
	let status = last_run(&db, user_id)?;
	assert!(status.last_success_at.is_some());
	assert!(status.last_error.is_none());
	Ok(())
}

#[test]
fn failure_keeps_the_previous_success() -> Result<()> {
	let dir = TestDir::named("frammy-memory-run-failure")?;
	let db = test_db(dir.path())?;
	let user_id = UserId::new();

	record_success(&db, user_id)?;
	let stored: MemoryRun = db
		.get_record(MEMORY_RUNS_GET, vec![DbValue::Text(user_id.to_string())])?
		.expect("the success wrote a row");

	record_failure(&db, user_id, Some(&stored), "later failure")?;
	let status = last_run(&db, user_id)?;
	assert_eq!(status.last_success_at, stored.last_success_at);
	assert_eq!(status.last_error.as_deref(), Some("later failure"));
	Ok(())
}

// --- the admin trigger ---

#[test]
fn manual_pass_ignores_due_and_skips_the_toggle_only_for_the_admin() {
	let admin = UserId::new();
	let someone = UserId::new();

	let scheduled = Pass::Scheduled;
	assert!(!scheduled.ignores_due());
	assert!(!scheduled.bypasses_toggle(admin));

	let manual = Pass::Manual {
		admin,
	};
	assert!(manual.ignores_due());
	assert!(manual.bypasses_toggle(admin));
	assert!(!manual.bypasses_toggle(someone));
}

#[test]
fn admin_runs_lists_every_account_with_its_bookkeeping() -> Result<()> {
	let dir = TestDir::named("frammy-memory-admin-runs")?;
	let db = test_db(dir.path())?;
	let ran = UserId::new();
	let never = UserId::new();

	for (id, email, role) in [(ran, "b@example.com", "user"), (never, "a@example.com", "admin")] {
		db.execute(
			schemas::USERS_INSERT,
			vec![
				DbValue::Text(id.to_string()),
				DbValue::Text(email.to_string()),
				DbValue::Null,
				DbValue::Text("hash".to_string()),
				DbValue::Text(role.to_string()),
				DbValue::Text("2026-01-01T00:06:00Z".to_string()),
			],
		)?;
	}
	record_failure(&db, ran, None, "the model was unreachable")?;

	let runs = admin_runs(&db)?;
	assert_eq!(runs.accounts.len(), 2);
	// sorted by email; the never-ran account carries no bookkeeping
	assert_eq!(runs.accounts[0].email.as_str(), "a@example.com");
	assert!(runs.accounts[0].last_attempt_at.is_none());
	assert!(runs.accounts[0].last_error.is_none());
	assert_eq!(runs.accounts[1].user_id, ran);
	assert_eq!(runs.accounts[1].last_error.as_deref(), Some("the model was unreachable"));
	assert!(!*runs.running);
	Ok(())
}

// --- helpers ---

/// SafePath pair the way config builds them, inside the temp data dir.
fn temp_paths(dir: &std::path::Path) -> Result<(SafePath, SafePath)> {
	let dir_str = dir
		.to_str()
		.ok_or_else(|| Error::Config(format!("non-utf8 temp dir: {}", dir.display())))?;
	Ok((
		SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	))
}

fn test_db(dir: &std::path::Path) -> Result<Database> {
	let (db_path, key_path) = temp_paths(dir)?;
	Database::open(&db_path, &key_path)
}
