//! Background memory extraction (Path C of docs/memories.md): the daily job
//! that reads each account's new chat messages since its per-conversation
//! cursor and folds the lasting, non-sensitive parts into the memory files.
//! Raw messages are never modified — the model edits the files through the
//! chat agent's own memory tools (`read_memory`, `save_memory`,
//! `delete_memory`) and nothing else. A failed run advances nothing, so the
//! next tick retries over the same window. After a run's extraction a
//! second round compacts: the largest files go back to the model to be
//! rewritten lean, merged or split.

use crate::{
	Error, Result,
	core::{
		handlers::{
			chat::{chat_tools, compaction::render_messages},
			memory::memories,
			providers::keys as provider_keys,
			settings::{
				instance_settings, instruction::resolve_model, user_settings as user_settings_core,
			},
			storage::UserStorage,
			tasks::{record_failure as record_run_failure, record_success as record_run_success},
			usage as usage_accounting,
		},
		models::{
			auth::{UserId, UserRow},
			chat::conversations::{Conversation, ConversationId, Message},
			config::{DataDir, LocalModelsUrl},
			filesystem::SafePath,
			memory::{
				memories::MemoryFile,
				memory_extraction::{
					AdminMemoryRun, AdminMemoryRuns, MemoryCompaction, MemoryProgress, MemoryRun,
					MemoryRunStatus, RunActive,
				},
			},
			providers::keys::{LOCAL_PROVIDER_ID, ProviderId},
			settings::AllowedModel,
			tasks::{TaskDetail, TaskName},
			usage::TaskType,
		},
		prompts,
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::providers::{
		ChatContent, ChatMessage, ChatRequest, ChatRole, Provider, ProviderEvent,
		RegisteredProvider, ToolCall, session_id,
	},
};
use chrono::{DateTime, Duration, Utc};
use futures_util::StreamExt;
use std::{collections::HashMap, sync::Arc};
use tokio::{sync::Mutex, task::spawn_blocking};

// --- Constants ---

/// The scheduler tick: one memory pass per day.
pub const MEMORY_TASK_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// A failed run is not retried until this long after its attempt: skip the
/// day, try again tomorrow.
pub const RETRY_AFTER_FAILURE_SECS: u64 = 24 * 60 * 60;

/// The cadence when the run goes to a paid provider instead of the local
/// model: every few days, not daily.
pub const PAID_CADENCE_SECS: u64 = 3 * 24 * 60 * 60;

/// At most this many conversations per run, oldest-with-new-messages first.
pub const CONVERSATIONS_PER_RUN: usize = 6;

/// At most this many messages per conversation enter the prompt. A
/// conversation with no cursor starts from the tail only.
pub const MESSAGES_PER_CONVERSATION: usize = 60;

/// At most this many `save_memory` / `delete_memory` calls per run.
pub const MAX_WRITES_PER_RUN: usize = 10;

/// The extraction rounds' write budget; the compaction round gets its own,
/// smaller one, so tightening never eats into what the extraction wrote.
pub const MAX_COMPACT_WRITES: usize = 5;

/// At most this many files enter one run's compaction round.
pub const MAX_COMPACTS_PER_RUN: usize = 4;

/// A file at or over this size enters the compaction round — deliberately
/// below the ~150-line split point, so a long-but-lean file also gets a
/// pass and the model decides between tightening and splitting. A size
/// limit, not a judgment on the file: the threshold bounds the tokens the
/// tree costs in context, not its bytes on disk.
pub const MEMORY_COMPACT_MIN_BYTES: usize = 3 * 1024;

/// How long after its last compaction a file is eligible again even when it
/// did not grow: the model may see it differently a week later.
pub const COMPACT_REPEAT_AFTER_SECS: u64 = 7 * 24 * 60 * 60;

/// Everything the job needs. Built once at startup.
#[derive(Clone)]
pub struct MemoryContext {
	pub db: Arc<Database>,
	pub data_dir: Arc<DataDir>,
	pub local_models_url: Option<LocalModelsUrl>,
}

// --- Scheduler job ---

/// One extraction pass at a time per process: the daily tick and an admin
/// trigger serialize here, so no account is extracted by two overlapping
/// passes.
static RUN_LOCK: Mutex<()> = Mutex::const_new(());

/// Why a pass is running: the daily tick respects each account's toggle and
/// due cadence; an admin trigger runs accounts now, ignoring the due cadence,
/// and ignores the toggle on the triggering admin's own account.
#[derive(Clone, Copy)]
enum Pass {
	Scheduled,
	Manual {
		admin: UserId,
	},
}

impl Pass {
	fn bypasses_toggle(self, user_id: UserId) -> bool {
		matches!(self, Pass::Manual { admin } if admin == user_id)
	}

	fn ignores_due(self) -> bool {
		matches!(self, Pass::Manual { .. })
	}
}

/// One scheduler pass over every account. A single user's failure is logged
/// and skipped, so one bad account never blocks the tick. Waits for a manual
/// pass in flight before starting.
pub async fn tick(ctx: MemoryContext) -> Result<()> {
	let _guard = RUN_LOCK.lock().await;
	pass(&ctx, Pass::Scheduled).await
}

/// Admin trigger: starts a manual pass over every account on its own task.
/// Sequential like the daily tick; fails with [`Error::Conflict`] when a pass
/// is already running.
pub fn trigger_all(ctx: MemoryContext, admin: UserId) -> Result<()> {
	let guard = RUN_LOCK
		.try_lock()
		.map_err(|_| Error::Conflict("memory extraction is already running".to_string()))?;
	tokio::spawn(async move {
		let _guard = guard;
		tracing::info!("memory extraction (admin {admin}): manual pass over all accounts");
		if let Err(e) = pass(
			&ctx,
			Pass::Manual {
				admin,
			},
		)
		.await
		{
			tracing::warn!("memory extraction manual pass: {}", e.reason_or_label());
		}
	});
	Ok(())
}

/// Whether a pass is running right now (admin status response).
pub fn is_running() -> bool {
	RUN_LOCK.try_lock().is_err()
}

/// One pass over every account, one after the other.
async fn pass(ctx: &MemoryContext, mode: Pass) -> Result<()> {
	let users: Vec<UserRow> = ctx.db.get_records(schemas::USERS_LIST_IDS, vec![])?;
	for user in users {
		if let Err(e) = run_user(ctx, user.id, mode).await {
			tracing::warn!("memory extraction (user {}): {}", user.id, e.reason_or_label());
		}
	}
	Ok(())
}

/// Runs one account's extraction when the pass allows it. Off by default
/// (`background_memories`); the model follows the account's
/// run-tasks-locally setting (`resolve_task_model`), daily for the local
/// model and every few days for a paid one.
async fn run_user(ctx: &MemoryContext, user_id: UserId, mode: Pass) -> Result<()> {
	if !mode.bypasses_toggle(user_id)
		&& !user_settings_core::background_memories(&ctx.db, user_id)?.on()
	{
		tracing::debug!("memory extraction (user {user_id}): not enabled");
		return Ok(());
	}

	let run: Option<MemoryRun> =
		ctx.db.get_record(schemas::MEMORY_RUNS_GET, vec![DbValue::Text(user_id.to_string())])?;
	let (provider, model) = resolve_model(&ctx.db, user_id)?;

	if !mode.ignores_due() && !is_due(Utc::now(), run.as_ref(), cadence_for(&provider)) {
		tracing::debug!("memory extraction (user {user_id}): not due yet");
		return Ok(());
	}

	tracing::info!("memory extraction (user {user_id}): starting via {}", provider);

	if let Err(e) = extract(ctx, user_id, &provider, &model).await {
		record_run_failure(
			&ctx.db,
			TaskName::MemoryExtraction,
			user_id,
			TaskDetail::new("extraction"),
			e.reason_or_label(),
		);
		record_failure(&ctx.db, user_id, run.as_ref(), e.reason_or_label())?;
		return Err(e);
	}
	record_run_success(&ctx.db, TaskName::MemoryExtraction, user_id, TaskDetail::new("extraction"));
	// Best-effort: a failed compaction is logged, the run still succeeds.
	if let Err(e) = compact(ctx, user_id, &provider, &model).await {
		tracing::warn!("memory compaction (user {user_id}): {}", e.reason_or_label());
	}
	record_success(&ctx.db, user_id)
}

/// The due rule: an attempt happened no more recently than one day ago (a
/// failed run skips the day) and the last success is older than the
/// cadence. A first run is always due.
fn is_due(now: DateTime<Utc>, run: Option<&MemoryRun>, cadence: Duration) -> bool {
	let Some(run) = run else {
		return true;
	};
	now - run.last_attempt_at >= Duration::seconds(RETRY_AFTER_FAILURE_SECS as i64)
		&& run.last_success_at.is_none_or(|success| now - success >= cadence)
}

/// Daily for the local model, every few days for a paid provider.
fn cadence_for(provider: &ProviderId) -> Duration {
	let seconds = if provider.as_str() == LOCAL_PROVIDER_ID {
		RETRY_AFTER_FAILURE_SECS
	} else {
		PAID_CADENCE_SECS
	};
	Duration::seconds(seconds as i64)
}

// --- The run ---

/// The current memory state the model edits against: the profile in full
/// (capped, the same slice chats carry) plus the one-line index. Callers
/// append their own section header after it.
fn memories_state_block(ctx: &MemoryContext, user_id: UserId) -> Result<String> {
	let root = memories::memories_dir(&ctx.data_dir, user_id)?;
	let profile = memories::profile_block(&root, memories::PROFILE_MAX_CHARS)?;
	let index = memories::index_block(&root)?;

	let mut block = String::from("## Current memories\n\n");
	if profile.is_empty() && index.is_empty() {
		block.push_str("(no memories yet)\n\n");
	} else {
		if !profile.is_empty() {
			block.push_str("### profile.md\n\n");
			block.push_str(&profile);
			block.push_str("\n\n");
		}
		if !index.is_empty() {
			block.push_str("### Memory files\n\n");
			block.push_str(&index);
			block.push_str("\n\n");
		}
	}
	Ok(block)
}

async fn extract(
	ctx: &MemoryContext,
	user_id: UserId,
	provider: &ProviderId,
	model: &AllowedModel,
) -> Result<()> {
	// Cursor rows for deleted conversations would never advance again.
	ctx.db.execute(
		schemas::MEMORY_PROGRESS_DELETE_MISSING,
		vec![DbValue::Text(user_id.to_string())],
	)?;

	let conversations: Vec<Conversation> = ctx.db.get_records(
		schemas::CONVERSATIONS_LIST_BY_USER,
		vec![DbValue::Text(user_id.to_string())],
	)?;
	let progress: Vec<MemoryProgress> = ctx.db.get_records(
		schemas::MEMORY_PROGRESS_LIST_BY_USER,
		vec![DbValue::Text(user_id.to_string())],
	)?;
	let cursors: HashMap<ConversationId, MemoryProgress> =
		progress.into_iter().map(|row| (row.conversation_id, row)).collect();

	// Which conversations carry new messages; oldest activity first, so a
	// backlog does not starve behind the newest chats.
	let mut pending: Vec<(Conversation, Vec<Message>)> = Vec::new();
	for conversation in conversations {
		let cursor = cursors.get(&conversation.id);
		let candidates: Vec<Message> = match cursor {
			Some(cursor) => ctx.db.get_records(
				schemas::MESSAGES_LIST_FROM,
				vec![
					DbValue::Text(conversation.id.to_string()),
					DbValue::Text(cursor.last_message_created_at.to_rfc3339()),
					DbValue::Text(user_id.to_string()),
				],
			)?,
			None => ctx.db.get_records(
				schemas::MESSAGES_LIST_BY_CONVERSATION,
				vec![
					DbValue::Text(conversation.id.to_string()),
					DbValue::Text(user_id.to_string()),
				],
			)?,
		};
		let new = messages_after_cursor(candidates, cursor);
		if !new.is_empty() {
			pending.push((conversation, new));
		}
	}
	pending.sort_by_key(|(conversation, _)| conversation.updated_at);

	// The run's window: the oldest pending conversations, each capped, until
	// the conversation budget is spent. Whatever stays behind keeps its
	// cursor and waits for the next run.
	let mut windows: Vec<(&Conversation, &[Message])> = Vec::new();
	for (conversation, new) in pending.iter().take(CONVERSATIONS_PER_RUN) {
		let start = new.len().saturating_sub(MESSAGES_PER_CONVERSATION);
		windows.push((conversation, &new[start..]));
	}

	if windows.is_empty() {
		tracing::debug!("memory extraction (user {user_id}): nothing new");
		return Ok(());
	}

	// One model conversation per conversation, oldest first. Each starts
	// from the memory files as they are at that moment, so it builds on
	// what the earlier ones wrote. The write budget is the run's, shared.
	let system = format!("{}\n\n{}", prompts::MEMORY_EXTRACT, prompts::MEMORY_STYLE);
	let total = windows.len();
	let mut writes = 0usize;
	let mut failed = 0usize;
	for (conversation, window) in windows {
		let title = conversation
			.title
			.as_ref()
			.map(|t| t.to_string())
			.unwrap_or_else(|| "untitled conversation".to_string());
		let mut input = memories_state_block(ctx, user_id)?;
		input.push_str("## New messages\n\n");
		input.push_str(&format!("### {title}\n\n"));
		input.push_str(&render_messages(window));
		input.push('\n');

		// A failed conversation keeps its cursor and waits for the next
		// run; the rest of the run goes on.
		if let Err(e) = run_memory_rounds(
			MemoryRounds {
				ctx: ctx.clone(),
				user_id,
				provider: provider.clone(),
				model: model.clone(),
				system: system.clone(),
				input,
				session: Some(session_id(&conversation.id)),
				write_cap: MAX_WRITES_PER_RUN,
			},
			&mut writes,
		)
		.await
		{
			tracing::warn!(
				"memory extraction (user {user_id}, conversation {}): {}",
				conversation.id,
				e.reason_or_label()
			);
			failed += 1;
			continue;
		}

		let last = &window[window.len() - 1];
		let updated = ctx.db.execute(
			schemas::MEMORY_PROGRESS_UPSERT,
			vec![
				DbValue::Text(conversation.id.to_string()),
				DbValue::Text(user_id.to_string()),
				DbValue::Text(last.id.to_string()),
				DbValue::Text(last.created_at.to_rfc3339()),
				DbValue::Text(Utc::now().to_rfc3339()),
			],
		)?;

		if updated != 1 {
			tracing::debug!(
				"memory progress skipped (user {}, conversation {}): conversation is no longer live",
				user_id,
				conversation.id
			);
		}
	}

	// The conversations that succeeded keep their progress; the run counts
	// as failed so the skipped ones are retried on the next due day.
	if failed > 0 {
		return Err(Error::Task(format!(
			"{failed} of {total} conversations failed; they wait for the next run",
		)));
	}

	tracing::info!("memory extraction (user {user_id}): done");
	Ok(())
}

/// The messages that come after the cursor: everything following it in the
/// created-then-insertion order. A cursor row that no longer resolves (the
/// message was removed) falls back to strictly-later created_at, so the run
/// can never stall on a deleted cursor message.
fn messages_after_cursor(messages: Vec<Message>, cursor: Option<&MemoryProgress>) -> Vec<Message> {
	let Some(cursor) = cursor else {
		return messages;
	};
	let mut after = Vec::new();
	let mut passed_cursor = false;
	for message in messages {
		if passed_cursor {
			after.push(message);
			continue;
		}
		if message.id == cursor.last_message_id {
			passed_cursor = true;
		} else if message.created_at > cursor.last_message_created_at {
			after.push(message);
		}
	}
	after
}

/// One model conversation's inputs: everything a set of memory rounds
/// needs, an extraction round or the compaction round. Owned values: the
/// context and ids clone cheaply, the texts are built by the caller anyway.
struct MemoryRounds {
	ctx: MemoryContext,
	user_id: UserId,
	provider: ProviderId,
	model: AllowedModel,
	system: String,
	input: String,
	/// `None` when the round is not conversation-tied (compaction).
	session: Option<String>,
	/// The round's write budget: `MAX_WRITES_PER_RUN` for extraction,
	/// `MAX_COMPACT_WRITES` for compaction.
	write_cap: usize,
}

/// One model conversation over the memory files — an extraction round or
/// the compaction round — with only the three memory tools offered. The
/// model reads and edits the files itself; it ends when it replies without
/// a tool call. Each round's reported usage goes into the usage ledger.
/// `writes` is the round's shared write budget, capped at `write_cap`.
async fn run_memory_rounds(rounds: MemoryRounds, writes: &mut usize) -> Result<()> {
	let MemoryRounds {
		ctx,
		user_id,
		provider,
		model,
		system,
		input,
		session,
		write_cap,
	} = rounds;
	let memories_root = memories::memories_dir(&ctx.data_dir, user_id)?;
	let storage = UserStorage::for_user(&ctx.data_dir, user_id)?;
	let api_key = provider_keys::load_key_or_empty(&ctx.db, user_id, &provider)?;
	let zero_retention = instance_settings::provider_zero_retention(&ctx.db, &provider)?;
	let client = RegisteredProvider::for_id(&provider, &api_key, ctx.local_models_url.as_ref())?;
	let tools = chat_tools::memory_tools();
	let mut messages = vec![ChatMessage::system(&system), ChatMessage::user(&input)];

	for _round in 0..chat_tools::MAX_MEMORY_TOOL_ROUNDS {
		let request = ChatRequest {
			model: model.to_string(),
			messages: messages.clone(),
			tools: tools.clone(),
			effort: None,
			zero_retention,
			session_id: session.clone(),
		};

		let mut stream = client.stream_chat(request).await?;
		let mut text = String::new();
		let mut calls: Vec<ToolCall> = Vec::new();
		let mut finished = false;
		while let Some(event) = stream.next().await {
			match event {
				ProviderEvent::Delta(delta) => text.push_str(&delta),
				ProviderEvent::Done {
					tool_calls,
					usage,
					..
				} => {
					calls = tool_calls;
					finished = true;
					if let Some(usage) = usage
						&& let Err(e) = usage_accounting::record_task_usage(
							&ctx.db,
							user_id,
							&provider,
							&model,
							TaskType::Memories,
							&usage,
						) {
						tracing::warn!("record memory task usage: {}", e.reason_or_label());
					}
					break;
				},
				ProviderEvent::Error(error) => return Err(Error::Provider(error)),
				_ => {},
			}
		}
		if !finished {
			return Err(Error::Task("provider stream ended without a result".to_string()));
		}
		// A reply without tool calls ends the round.
		if calls.is_empty() {
			return Ok(());
		}

		messages.push(ChatMessage {
			role: ChatRole::Assistant,
			content: ChatContent::Text(text),
			tool_call_id: None,
			tool_calls: calls.clone(),
		});
		for call in &calls {
			let output = run_memory_tool(&memories_root, &storage, call, write_cap, writes).await;
			messages.push(ChatMessage {
				role: ChatRole::Tool,
				content: ChatContent::Text(output),
				tool_call_id: Some(call.id.clone()),
				tool_calls: Vec::new(),
			});
		}
	}

	// The edits made so far stand, so this is not a failure: a retry would
	// go over the same messages and write them twice.
	tracing::warn!("memory job (user {user_id}): stopped at the tool-round limit");
	Ok(())
}

/// Runs one memory tool call for the round, off the async workers
/// (filesystem IO). Its text goes back to the model: a tool error is
/// reported there instead of failing the run, and once the write budget is
/// spent, further saves and deletes are refused.
async fn run_memory_tool(
	memories_root: &SafePath,
	storage: &UserStorage,
	call: &ToolCall,
	write_cap: usize,
	writes: &mut usize,
) -> String {
	let is_write = matches!(call.name.as_str(), "save_memory" | "delete_memory");
	if is_write && *writes >= write_cap {
		return "tool error: this run's memory write limit is reached, write no more".to_string();
	}
	if is_write {
		*writes += 1;
	}

	let root = memories_root.clone();
	let storage = storage.clone();
	let owned = call.clone();
	let executed = spawn_blocking(move || chat_tools::execute_memory_tool(&owned, &root, &storage))
		.await
		.unwrap_or_else(|e| Err(Error::Task(format!("tool task failed: {e}"))));
	let text = match executed {
		Ok(chat_tools::ToolOutput::Text(text)) => text,
		Ok(chat_tools::ToolOutput::Image(image)) => image.note().to_string(),
		Err(e) => {
			tracing::warn!("memory extraction: {} failed: {}", call.name, e.reason_or_label());
			format!("tool error: {e}")
		},
	};

	tracing::debug!("memory job: {} -> {} bytes", call.name, text.len());
	text
}

// --- The compaction round ---

/// The compaction round, after a run's extraction succeeded: the same
/// model gets the largest memory files and tightens, merges or splits them
/// through the memory tools, under its own smaller write budget. A tree
/// under the size threshold skips the model call entirely. Per-file
/// bookkeeping keeps a file from being compacted run after run: only a
/// file that grew, or one whose weekly repeat window elapsed, is selected
/// again — a repeat without growth is logged as a flag.
async fn compact(
	ctx: &MemoryContext,
	user_id: UserId,
	provider: &ProviderId,
	model: &AllowedModel,
) -> Result<()> {
	let files = memories::list_memory_files(&memories::memories_dir(&ctx.data_dir, user_id)?)?;
	let compacted: Vec<MemoryCompaction> = ctx.db.get_records(
		schemas::MEMORY_COMPACTIONS_LIST_BY_USER,
		vec![DbValue::Text(user_id.to_string())],
	)?;
	let selected = compact_selection(&files, &compacted);
	if selected.is_empty() {
		tracing::debug!("memory compaction (user {user_id}): nothing over the size threshold");
		return Ok(());
	}

	// A repeat without growth means the file stayed over the threshold after
	// its last compaction: allowed (the model may shrink it this time), but
	// worth a flag so stubborn files are visible in the logs. Paths are
	// user-chosen, so only the count is logged.
	let repeats = selected
		.iter()
		.filter(|file| {
			compacted
				.iter()
				.any(|row| row.path == file.path.as_str() && file.content.len() <= row.last_size)
		})
		.count();
	if repeats > 0 {
		tracing::warn!(
			"memory compaction (user {user_id}): {repeats} file(s) re-selected without shrinking"
		);
	}

	let mut input = memories_state_block(ctx, user_id)?;
	input.push_str("## Files to compact\n\n");
	for file in &selected {
		input.push_str(&format!("### {}\n\n{}\n\n", file.path, file.content));
	}

	let system = format!("{}\n\n{}", prompts::MEMORY_COMPACT, prompts::MEMORY_STYLE);
	let mut writes = 0usize;
	run_memory_rounds(
		MemoryRounds {
			ctx: ctx.clone(),
			user_id,
			provider: provider.clone(),
			model: model.clone(),
			system,
			input,
			session: None,
			write_cap: MAX_COMPACT_WRITES,
		},
		&mut writes,
	)
	.await?;

	// Bookkeeping: whatever the round changed, each selected file's row now
	// records the size it has on disk after the round, so only growth makes
	// it eligible again before the weekly window elapses. A file the round
	// merged away (deleted) leaves its row stale and harmless: nothing
	// matches its path anymore.
	let after = memories::list_memory_files(&memories::memories_dir(&ctx.data_dir, user_id)?)?;
	for file in &selected {
		let Some(current) = after.iter().find(|after| after.path == file.path) else {
			continue;
		};
		let count = compacted
			.iter()
			.find(|row| row.path == file.path.as_str())
			.map_or(0, |row| row.compact_count)
			+ 1;
		ctx.db.execute(
			schemas::MEMORY_COMPACTIONS_UPSERT,
			vec![
				DbValue::Text(user_id.to_string()),
				DbValue::Text(file.path.as_str().to_string()),
				DbValue::Text(Utc::now().to_rfc3339()),
				DbValue::Integer(current.content.len() as i64),
				DbValue::Integer(count as i64),
			],
		)?;
	}
	Ok(())
}

/// The compaction round's input: files at or over the size threshold that
/// are due again — grown past their last compacted size, or past the weekly
/// repeat window, or never compacted — largest first, capped.
fn compact_selection(files: &[MemoryFile], compacted: &[MemoryCompaction]) -> Vec<MemoryFile> {
	let mut candidates: Vec<&MemoryFile> = files
		.iter()
		.filter(|file| {
			file.content.len() >= MEMORY_COMPACT_MIN_BYTES
				&& compacted.iter().find(|row| row.path == file.path.as_str()).is_none_or(|row| {
					file.content.len() > row.last_size
						|| Utc::now() - row.last_compacted_at
							>= Duration::seconds(COMPACT_REPEAT_AFTER_SECS as i64)
				})
		})
		.collect();
	candidates.sort_by_key(|file| std::cmp::Reverse(file.content.len()));
	candidates.into_iter().take(MAX_COMPACTS_PER_RUN).cloned().collect()
}

// --- Run bookkeeping ---

fn record_success(db: &Database, user_id: UserId) -> Result<()> {
	upsert_run(db, user_id, Some(Utc::now()), Utc::now(), None)
}

/// A failed run records the attempt and the reason but keeps the previous
/// success, so the due rule retries over the same window tomorrow.
fn record_failure(
	db: &Database,
	user_id: UserId,
	previous: Option<&MemoryRun>,
	error: &str,
) -> Result<()> {
	upsert_run(
		db,
		user_id,
		previous.and_then(|run| run.last_success_at),
		Utc::now(),
		Some(error.chars().take(500).collect()),
	)
}

/// The settings status line: when the job last ran and last succeeded.
/// `None` when it has never run.
pub fn last_run(db: &Database, user_id: UserId) -> Result<MemoryRunStatus> {
	let run: Option<MemoryRun> =
		db.get_record(schemas::MEMORY_RUNS_GET, vec![DbValue::Text(user_id.to_string())])?;
	Ok(run.map_or(
		MemoryRunStatus {
			last_success_at: None,
			last_attempt_at: None,
			last_error: None,
		},
		|run| MemoryRunStatus {
			last_success_at: run.last_success_at,
			last_attempt_at: Some(run.last_attempt_at),
			last_error: run.last_error,
		},
	))
}

/// Admin: every account's run bookkeeping plus whether a pass is running.
pub fn admin_runs(db: &Database) -> Result<AdminMemoryRuns> {
	let accounts: Vec<AdminMemoryRun> = db.get_records(schemas::MEMORY_RUNS_LIST, vec![])?;

	Ok(AdminMemoryRuns {
		running: RunActive::new(is_running()),
		accounts,
	})
}

fn upsert_run(
	db: &Database,
	user_id: UserId,
	last_success_at: Option<DateTime<Utc>>,
	last_attempt_at: DateTime<Utc>,
	last_error: Option<String>,
) -> Result<()> {
	db.execute(
		schemas::MEMORY_RUNS_UPSERT,
		vec![
			DbValue::Text(user_id.to_string()),
			DbValue::from_option_text(last_success_at.map(|at| at.to_rfc3339())),
			DbValue::Text(last_attempt_at.to_rfc3339()),
			DbValue::from_option_text(last_error),
		],
	)?;
	Ok(())
}

#[cfg(test)]
#[path = "memory_extract.test.rs"]
mod tests;
