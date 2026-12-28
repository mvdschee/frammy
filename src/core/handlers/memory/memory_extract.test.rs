use super::*;
use crate::{
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::models::{
		auth::UserId, chat::conversations::ChatRole, filesystem::SafePath,
		memory::memories::MemoryPath,
	},
	repository::schemas::MEMORY_RUNS_GET,
	utils::{TestDir, seed_user},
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

fn message(id: &str, created_at: DateTime<Utc>) -> Result<Message> {
	let mut message =
		Message::try_new_text(ConversationId::new(), ChatRole::User, format!("content {id}"))?;
	message.id = crate::core::models::chat::conversations::ChatMessageId::parse(id)
		.map_err(|e| Error::Chat(format!("bad test message id: {e}")))?;
	message.created_at = created_at;
	Ok(message)
}

#[test]
fn cursor_skips_up_to_and_including_itself() -> Result<()> {
	let base = Utc::now();
	// two messages share the cursor's created_at: the earlier one (by row
	// order) must not slip through
	let all = vec![
		message("00000000-0000-0000-0000-000000000001", base)?,
		message("00000000-0000-0000-0000-000000000002", base)?,
		message("00000000-0000-0000-0000-000000000003", base + Duration::seconds(1))?,
	];
	let cursor = MemoryProgress {
		conversation_id: ConversationId::new(),
		user_id: UserId::new(),
		last_message_id: crate::core::models::chat::conversations::ChatMessageId::parse(
			"00000000-0000-0000-0000-000000000002",
		)
		.map_err(|e| Error::Chat(format!("bad test message id: {e}")))?,
		last_message_created_at: base,
		updated_at: base,
	};
	let after = messages_after_cursor(all, Some(&cursor));
	assert_eq!(after.len(), 1);
	assert_eq!(after[0].id.to_string(), "00000000-0000-0000-0000-000000000003");
	Ok(())
}

#[test]
fn no_cursor_means_everything_is_new() -> Result<()> {
	let all = vec![message("00000000-0000-0000-0000-000000000001", Utc::now())?];
	assert_eq!(messages_after_cursor(all, None).len(), 1);
	Ok(())
}

#[test]
fn missing_cursor_message_falls_back_to_created_at() -> Result<()> {
	let base = Utc::now();
	let all = vec![
		message("00000000-0000-0000-0000-000000000001", base)?,
		message("00000000-0000-0000-0000-000000000002", base + Duration::seconds(5))?,
	];
	// the cursor points at a message that is no longer in the list
	let cursor = MemoryProgress {
		conversation_id: ConversationId::new(),
		user_id: UserId::new(),
		last_message_id: crate::core::models::chat::conversations::ChatMessageId::parse(
			"00000000-0000-0000-0000-000000000099",
		)
		.map_err(|e| Error::Chat(format!("bad test message id: {e}")))?,
		last_message_created_at: base,
		updated_at: base,
	};
	let after = messages_after_cursor(all, Some(&cursor));
	assert_eq!(after.len(), 1);
	assert_eq!(after[0].id.to_string(), "00000000-0000-0000-0000-000000000002");
	Ok(())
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

/// The account storage scope rooted at the temp dir itself.
fn test_storage(dir: &std::path::Path) -> Result<UserStorage> {
	let dir_str = dir
		.to_str()
		.ok_or_else(|| Error::Config(format!("non-utf8 temp dir: {}", dir.display())))?;
	Ok(UserStorage::from_root(UserId::new(), SafePath::new(dir_str)?))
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
	let storage = test_storage(dir.path())?;
	let mut writes = 0usize;

	let saved = run_memory_tool(
		&root,
		&storage,
		&tool_call(
			"save_memory",
			r#"{"path":"people/jane.md","content":"---\nname: jane\n---\n- note"}"#,
		),
		MAX_WRITES_PER_RUN,
		&mut writes,
	)
	.await;
	assert!(saved.starts_with("saved memory people/jane.md"), "{saved}");
	assert_eq!(writes, 1);

	let read = run_memory_tool(
		&root,
		&storage,
		&tool_call("read_memory", r#"{"path":"people/jane.md"}"#),
		MAX_WRITES_PER_RUN,
		&mut writes,
	)
	.await;
	assert!(read.ends_with("- note"), "{read}");
	// reading is not a write
	assert_eq!(writes, 1);

	// only the memory tools exist here: a workspace tool is refused
	let refused = run_memory_tool(
		&root,
		&storage,
		&tool_call("write_file", r#"{"path":"notes.md","content":"x"}"#),
		MAX_WRITES_PER_RUN,
		&mut writes,
	)
	.await;
	assert!(refused.starts_with("tool error:"), "{refused}");

	let deleted = run_memory_tool(
		&root,
		&storage,
		&tool_call("delete_memory", r#"{"path":"people/jane.md"}"#),
		MAX_WRITES_PER_RUN,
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
	let storage = test_storage(dir.path())?;
	let mut writes = MAX_WRITES_PER_RUN;

	let refused = run_memory_tool(
		&root,
		&storage,
		&tool_call("save_memory", r#"{"path":"people/jane.md","content":"- note"}"#),
		MAX_WRITES_PER_RUN,
		&mut writes,
	)
	.await;
	assert!(refused.starts_with("tool error:"), "{refused}");
	assert_eq!(writes, MAX_WRITES_PER_RUN);
	Ok(())
}

// --- compact_selection ---

fn memory_file(path: &str, content_len: usize) -> Result<MemoryFile> {
	Ok(MemoryFile {
		path: MemoryPath::try_new(path)?,
		content: "x".repeat(content_len),
		updated_at: Utc::now(),
	})
}

#[test]
fn compaction_picks_oversized_files_largest_first() -> Result<()> {
	let files = vec![
		memory_file("areas/small.md", MEMORY_COMPACT_MIN_BYTES - 1)?,
		memory_file("areas/big.md", MEMORY_COMPACT_MIN_BYTES + 400)?,
		memory_file("topics/mid.md", MEMORY_COMPACT_MIN_BYTES)?,
	];
	let selected = compact_selection(&files, &[]);
	// largest first, the under-threshold file stays out
	assert_eq!(
		selected.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
		["areas/big.md", "topics/mid.md"]
	);
	Ok(())
}

#[test]
fn compaction_is_capped_and_skips_a_small_tree() -> Result<()> {
	// more oversized files than the cap: only the largest survive
	let files: Vec<MemoryFile> = (0..6)
		.map(|i| {
			memory_file(&format!("areas/file-{i}.md"), MEMORY_COMPACT_MIN_BYTES + 100 * (5 - i))
		})
		.collect::<Result<Vec<_>>>()?;
	let selected = compact_selection(&files, &[]);
	assert_eq!(selected.len(), MAX_COMPACTS_PER_RUN);
	assert_eq!(selected[0].path.as_str(), "areas/file-0.md");

	// everything under the threshold: nothing to compact
	let small = vec![memory_file("topics/lean.md", MEMORY_COMPACT_MIN_BYTES - 1)?];
	assert!(compact_selection(&small, &[]).is_empty());
	assert!(compact_selection(&[], &[]).is_empty());
	Ok(())
}

// --- compact bookkeeping ---

fn compaction_row(path: &str, last_size: usize, days_ago: i64) -> MemoryCompaction {
	MemoryCompaction {
		user_id: UserId::new(),
		path: path.to_string(),
		last_compacted_at: Utc::now() - Duration::days(days_ago),
		last_size,
		compact_count: 1,
	}
}

#[test]
fn a_just_compacted_file_is_not_picked_again() -> Result<()> {
	let files = vec![memory_file("areas/big.md", MEMORY_COMPACT_MIN_BYTES + 100)?];
	let rows = vec![compaction_row("areas/big.md", MEMORY_COMPACT_MIN_BYTES + 100, 1)];
	assert!(compact_selection(&files, &rows).is_empty());
	Ok(())
}

#[test]
fn a_file_past_the_repeat_window_is_picked_again() -> Result<()> {
	let files = vec![memory_file("areas/big.md", MEMORY_COMPACT_MIN_BYTES + 100)?];
	let rows = vec![compaction_row("areas/big.md", MEMORY_COMPACT_MIN_BYTES + 100, 8)];
	let selected = compact_selection(&files, &rows);
	assert_eq!(selected.len(), 1);
	Ok(())
}

#[test]
fn a_grown_file_is_picked_again_immediately() -> Result<()> {
	let files = vec![memory_file("areas/big.md", MEMORY_COMPACT_MIN_BYTES + 200)?];
	let rows = vec![compaction_row("areas/big.md", MEMORY_COMPACT_MIN_BYTES + 100, 0)];
	let selected = compact_selection(&files, &rows);
	assert_eq!(selected.len(), 1);
	Ok(())
}

#[test]
fn bookkeeping_for_other_paths_does_not_block() -> Result<()> {
	let files = vec![memory_file("areas/big.md", MEMORY_COMPACT_MIN_BYTES + 100)?];
	let rows = vec![compaction_row("areas/other.md", MEMORY_COMPACT_MIN_BYTES + 100, 0)];
	let selected = compact_selection(&files, &rows);
	assert_eq!(selected.len(), 1);
	Ok(())
}

// --- run bookkeeping against the real store ---

#[test]
fn success_and_failure_bookkeeping_round_trip() -> Result<()> {
	let dir = TestDir::named("frammy-memory-run-bookkeeping")?;
	let db = test_db(dir.path())?;

	let user_id = seed_user(&db, UserId::new());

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
	let user_id = seed_user(&db, UserId::new());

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
				DbValue::Integer(0),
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
