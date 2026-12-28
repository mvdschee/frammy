//! Background compaction (Path A of docs/compaction.md): the scheduler job
//! that summarizes idle conversations over the soft cap, and the history
//! injection the next chat turn sends instead of the compacted-away messages.
//! The cheap path only: it never runs while someone is waiting. Raw messages
//! are never touched — a compaction is a view transformation, re-doable and
//! auditable.

use crate::{
	Error, Result,
	core::{
		handlers::{
			chat::conversations::{attach_rows, load_owned_conversation, to_chat_message},
			providers::keys::load_key_or_empty,
			settings::{
				instance_settings::{
					load_context_window, provider_zero_retention, resolve_task_model,
				},
				user_settings::background_compaction,
			},
			tasks::{record_failure, record_success},
			usage as usage_accounting,
		},
		models::{
			auth::UserId,
			chat::{
				compaction::{
					Compaction, CompactionRun, CompactionStatus, CompactionSummary,
					EstimatedTokens, KeyMoment,
				},
				conversations::{ChatMessageId, ChatRole, Conversation, ConversationId, Message},
			},
			config::{DataDir, LocalModelsUrl},
			providers::keys::Effort,
			settings::ContextWindow,
			tasks::{TaskDetail, TaskName},
			usage::TaskType,
		},
		prompts,
	},
	repository::{
		db::{Database, DbValue},
		schemas::{
			COMPACTIONS_INSERT, COMPACTIONS_LATEST_BY_CONVERSATION, COMPACTIONS_RECENT_FOR_USER,
			CONVERSATIONS_LIST_COMPACTION_CANDIDATES, CONVERSATIONS_MARK_COMPACTION_CHECKED,
			CONVERSATIONS_RETURNS_INC, MESSAGES_LIST_BY_CONVERSATION,
		},
	},
	services::providers::{
		ChatMessage, ChatRequest, Provider, ProviderEvent, RegisteredProvider, ToolCall, session_id,
	},
	utils::json_error_location,
};
use chrono::{Duration, Utc};
use futures_util::StreamExt;
use serde::Deserialize;
use std::sync::Arc;

// --- Constants (docs/compaction.md) ---

/// The scheduler tick: how often stale candidates are checked.
pub const COMPACTION_TASK_INTERVAL_SECS: u64 = 15 * 60;

/// A conversation is stale when nothing happened for this long and its last
/// message is an assistant turn (nobody is mid-question).
pub const COMPACTION_IDLE_THRESHOLD_SECS: u64 = 30 * 60;

/// At most this many conversations per tick, oldest first.
pub const COMPACTION_CANDIDATES_PER_TICK: usize = 4;

/// A conversation is compacted only after the user has come back to it at
/// least this many times (`returns` column, counted by `note_return`). A
/// one-off long session dies with its chat — compacting it costs a model
/// call and buys nothing; the durable parts of such a session belong to the
/// memory flow instead.
pub const MIN_RETURNS: i64 = 2;

/// Soft cap on the estimated window share: below it, do nothing — the
/// cheapest token is the one never sent. The background scheduler's trigger:
/// start compacting once a conversation has used 50% of its window — the
/// same point the chat UI asks the user, so a background-eligible chat is
/// already compacted when the button would appear.
pub const SOFT_CAP_RATIO: f64 = 0.50;

/// Hard cap on the estimated window share: at it, compaction is required
/// before the next turn. Measured against the model's full context window —
/// the same ruler the chat UI's donut and the compact button use — so the
/// gate can never contradict what the UI shows. A conversation at the hard
/// cap never sends an un-compacted turn to the provider.
pub const HARD_CAP_RATIO: f64 = 0.90;

/// Which prompt and effort a compaction run uses. Fast is the live
/// conversation's tier: single call, terse, minimum effort. Quality is the
/// background tier: full template, provider default effort, no time pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactionTier {
	Fast,
	Quality,
}

impl CompactionTier {
	fn prompt(self) -> &'static str {
		match self {
			Self::Fast => prompts::COMPACTION_FAST,
			Self::Quality => prompts::COMPACTION_QUALITY,
		}
	}

	fn effort(self) -> Option<Effort> {
		match self {
			Self::Fast => Some(Effort::Minimal),
			Self::Quality => None,
		}
	}
}

/// The chat-UI "compact now" button's threshold, against the model's full
/// context window (the way other tools show context usage): the button asks
/// the user to compact at 50% of the window.
pub const COMPACT_BUTTON_RATIO: f64 = 0.50;

/// The recency window: the last 6 turns, or the last quarter of the model's
/// window, whichever is smaller. Passes through verbatim on both paths.
pub const RECENCY_TURNS: usize = 6;
pub const RECENCY_WINDOW_RATIO: f64 = 0.25;

/// The doc-approved estimate until a provider tokenizer exists.
pub const EST_CHARS_PER_TOKEN: u64 = 4;

/// Tool results are truncated to head + tail before they enter the summary
/// prompt; the middle of a long payload rarely decides anything.
pub const TOOL_RESULT_TOKENS: u64 = 512;

/// How many recent compaction runs the settings status list shows.
pub const RECENT_RUNS_LIMIT: usize = 5;

/// Everything the scheduler job needs. Built once at startup.
#[derive(Clone)]
pub struct CompactionContext {
	pub db: Arc<Database>,
	pub local_models_url: Option<LocalModelsUrl>,
}

// --- Returns (the resume signal) ---

/// Counts a "return": a send arriving after the idle threshold, meaning the
/// user came back to this conversation later rather than finishing it in one
/// sitting. Called at the start of `send_message`, while
/// `conversation.updated_at` still holds the pre-send value (`insert_message`
/// touches it only afterwards). The count gates background compaction — see
/// [`MIN_RETURNS`].
pub fn note_return(db: &Database, conversation: &Conversation) -> Result<()> {
	let idle = (Utc::now() - conversation.updated_at).num_seconds();
	if idle < COMPACTION_IDLE_THRESHOLD_SECS as i64 {
		return Ok(());
	}
	let updated = db.execute(
		CONVERSATIONS_RETURNS_INC,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.user_id.to_string()),
		],
	)?;
	if updated != 1 {
		return Err(Error::NotFound("conversation not found".to_string()));
	}
	Ok(())
}

// --- Scheduler job ---

/// One scheduler pass over the stale candidates. A single conversation's
/// failure is logged and skipped, so one bad chat never blocks the tick.
pub async fn tick(ctx: CompactionContext) -> Result<()> {
	let stale_cutoff =
		(Utc::now() - Duration::seconds(COMPACTION_IDLE_THRESHOLD_SECS as i64)).to_rfc3339();
	let candidates: Vec<Conversation> = ctx.db.get_records(
		CONVERSATIONS_LIST_COMPACTION_CANDIDATES,
		vec![
			DbValue::Text(stale_cutoff),
			DbValue::Integer(COMPACTION_CANDIDATES_PER_TICK as i64),
			DbValue::Integer(MIN_RETURNS),
		],
	)?;

	if candidates.is_empty() {
		tracing::debug!("compaction tick: no stale candidates");
		return Ok(());
	}
	tracing::info!(
		"compaction tick: {} stale candidate(s) to check (max {} per tick)",
		candidates.len(),
		COMPACTION_CANDIDATES_PER_TICK
	);

	for conversation in candidates {
		match compact_if_eligible(&ctx, &conversation).await {
			Ok(()) => {
				if let Err(e) = mark_checked(&ctx.db, &conversation) {
					tracing::warn!(
						"background compaction (conversation {}): recording the check failed: {}",
						conversation.id,
						e.label()
					);
				}
			},
			Err(e) => {
				tracing::warn!(
					"background compaction (conversation {}): {}",
					conversation.id,
					e.reason_or_label()
				);
				record_failure(
					&ctx.db,
					TaskName::Compaction,
					conversation.user_id,
					TaskDetail::new(format!("conversation {}", conversation.id)),
					e.reason_or_label(),
				);
			},
		}
	}
	Ok(())
}

/// Records the conversation state (`updated_at`) this tick evaluated, so the
/// next tick skips it until new activity. A failure (or a message arriving
/// mid-check, where the guarded update matches no row) leaves the chat a
/// candidate for the next tick.
fn mark_checked(db: &Database, conversation: &Conversation) -> Result<()> {
	db.execute(
		CONVERSATIONS_MARK_COMPACTION_CHECKED,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.user_id.to_string()),
			DbValue::Text(conversation.updated_at.to_rfc3339()),
		],
	)?;
	Ok(())
}

/// Runs the gates in order — owner opt-in, nothing-new, soft cap — and
/// compacts the conversation when all of them pass.
async fn compact_if_eligible(ctx: &CompactionContext, conversation: &Conversation) -> Result<()> {
	// The owner's choice comes first: off means no summarization call is
	// ever made, whatever the token count says.
	if !background_compaction(&ctx.db, conversation.user_id)?.on() {
		tracing::debug!(
			"background compaction (conversation {}): skipped — the owner has not enabled it",
			conversation.id
		);
		return Ok(());
	}

	let latest: Option<Compaction> = ctx.db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.user_id.to_string()),
		],
	)?;
	// Nothing new since the last run: already compacted in this state.
	if latest.as_ref().is_some_and(|c| c.created_at >= conversation.updated_at) {
		tracing::debug!(
			"background compaction (conversation {}): skipped — nothing new since the last run",
			conversation.id
		);
		return Ok(());
	}

	let window = match context_window(&ctx.db, conversation)? {
		Some(window) => window,
		None => {
			tracing::debug!(
				"background compaction (conversation {}): skipped — {} has no saved context window",
				conversation.id,
				conversation.model
			);
			return Ok(());
		},
	};

	let history = load_history(&ctx.db, conversation.user_id, conversation.id)?;
	let estimated = estimate_tokens(&history);
	let soft_cap = (window.value() as f64 * SOFT_CAP_RATIO) as u64;
	if estimated.value() < soft_cap {
		tracing::debug!(
			"background compaction (conversation {}): skipped — ~{} tokens is under the soft cap of {}, nothing to compact",
			conversation.id,
			estimated.value(),
			soft_cap
		);
		return Ok(());
	}

	// Recency window: the last turns, shrunk until it fits its window share,
	// never below one turn (the live question is never summarized).
	let start = recency_split(&history, window.value());

	if start == 0 {
		// Nothing older than the recency window: there is nothing to
		// summarize that the tail does not already carry verbatim.
		tracing::debug!(
			"background compaction (conversation {}): skipped — nothing older than the recency window",
			conversation.id
		);
		return Ok(());
	}

	tracing::info!(
		"background compaction (conversation {}): starting — ~{} tokens (soft cap {}) over {} messages, tail of {} verbatim, model {}",
		conversation.id,
		estimated.value(),
		soft_cap,
		start,
		history.len() - start,
		conversation.model
	);

	let compaction = compact_conversation(
		ctx,
		conversation,
		&history[..start],
		&history[start..],
		estimated,
		latest.as_ref(),
		CompactionTier::Quality,
	)
	.await?;

	tracing::info!(
		"background compaction (conversation {}): compacted ~{} → ~{} tokens via {}",
		conversation.id,
		compaction.tokens_before.value(),
		compaction.tokens_after.value(),
		compaction.model
	);
	record_success(
		&ctx.db,
		TaskName::Compaction,
		conversation.user_id,
		TaskDetail::new(format!("conversation {}", conversation.id)),
	);
	Ok(())
}

// --- Manual compaction (the "compact now" action) ---

/// The chat-UI status for one conversation: what the next turn would send
/// under the current compaction state, and whether the "compact now" button
/// should show. Ownership is the caller's gate (`load_owned_conversation`,
/// the same check every conversation route uses).
pub fn compaction_status(db: &Database, conversation: &Conversation) -> Result<CompactionStatus> {
	let latest: Option<Compaction> = db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.user_id.to_string()),
		],
	)?;
	let history = load_history(db, conversation.user_id, conversation.id)?;
	let estimated = would_send_estimate(&history, latest.as_ref());
	let window = context_window(db, conversation)?;
	// The button reads against the model's full window, the way other tools
	// show context usage: at 50% of the window the user should decide.
	let suggested = window.is_some_and(|window| {
		estimated.value() >= (window.value() as f64 * COMPACT_BUTTON_RATIO) as u64
	});
	// The gate the next send actually enforces: 90% of the window, the same
	// ruler the donut shows. The UI blocks the composer on it; the send's
	// own check stays authoritative.
	let hard_capped = window
		.is_some_and(|window| estimated.value() >= (window.value() as f64 * HARD_CAP_RATIO) as u64);
	Ok(CompactionStatus {
		conversation_id: conversation.id,
		estimated_tokens: estimated,
		context_window: window,
		suggested,
		hard_capped,
		latest,
	})
}

/// The manual path: the explicit "compact now" run. It skips the scheduler's
/// eligibility gates — idle, returns, soft cap and the owner's background
/// toggle are not consulted — but keeps the correctness checks: nothing-new
/// returns the stored row without a model call, a saved context window is
/// required, and a conversation that fits its recency window has nothing to
/// compact. The model follows the account's run-tasks-locally setting.
pub async fn compact_now(
	ctx: &CompactionContext,
	conversation: &Conversation,
) -> Result<Compaction> {
	let latest: Option<Compaction> = ctx.db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.user_id.to_string()),
		],
	)?;
	// Already compacted in this state: the button is idempotent.
	if let Some(latest) = latest.as_ref().filter(|c| c.created_at >= conversation.updated_at) {
		return Ok(latest.clone());
	}

	let window = context_window(&ctx.db, conversation)?.ok_or_else(|| {
		Error::Chat(format!(
			"{} has no saved context window; set one to compact this conversation",
			conversation.model
		))
	})?;

	let history = load_history(&ctx.db, conversation.user_id, conversation.id)?;
	let estimated = estimate_tokens(&history);
	let start = recency_split(&history, window.value());
	if start == 0 {
		return Err(Error::Chat("nothing older than the recency window to compact".to_string()));
	}

	compact_conversation(
		ctx,
		conversation,
		&history[..start],
		&history[start..],
		estimated,
		latest.as_ref(),
		CompactionTier::Fast,
	)
	.await
}

/// The hard-cap gate the next send enforces: what that send would carry
/// (the current would-send estimate plus the incoming message) against 90%
/// of the model's context window — the same ruler the chat UI shows, so the
/// gate never fires where the donut disagrees. Compaction is required before
/// the turn — a conversation at the hard cap never sends an un-compacted
/// turn to the provider. No saved context window means no gate: compaction
/// is disabled there anyway. `incoming` is the new user message's estimate,
/// supplied by the caller.
pub fn hard_cap_check(
	db: &Database,
	conversation: &Conversation,
	incoming: EstimatedTokens,
) -> Result<()> {
	let Some(window) = context_window(db, conversation)? else {
		return Ok(());
	};
	let latest: Option<Compaction> = db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text(conversation.user_id.to_string()),
		],
	)?;
	let history = load_history(db, conversation.user_id, conversation.id)?;
	let estimated = would_send_estimate(&history, latest.as_ref()).value() + incoming.value();
	let hard_cap = (window.value() as f64 * HARD_CAP_RATIO) as u64;
	if estimated < hard_cap {
		return Ok(());
	}
	Err(Error::ContextHardCap(format!(
		"the next send would carry ~{} tokens, over the hard cap of {}; compact the conversation first",
		estimated, hard_cap
	)))
}

/// Core entry point for `POST /conversations/{id}/compact`: ownership, then
/// the manual run.
pub async fn compact_conversation_now(
	db: Arc<Database>,
	local_models_url: Option<LocalModelsUrl>,
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<Compaction> {
	let conversation = load_owned_conversation(&db, user_id, conversation_id)?;
	let ctx = CompactionContext {
		db,
		local_models_url,
	};
	compact_now(&ctx, &conversation).await
}

/// Core entry point for `GET /conversations/{id}/compaction`: ownership, then
/// the status.
pub fn conversation_compaction_status(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<CompactionStatus> {
	let conversation = load_owned_conversation(db, user_id, conversation_id)?;
	compaction_status(db, &conversation)
}

/// The account's most recent compaction runs, newest first — the settings
/// status list ("has background compaction run?"). Scoped by the caller's
/// user id through the conversations join; bounded to a handful of rows.
pub fn recent_compactions(db: &Database, user_id: UserId) -> Result<Vec<CompactionRun>> {
	db.get_records(
		COMPACTIONS_RECENT_FOR_USER,
		vec![DbValue::Text(user_id.to_string()), DbValue::Integer(RECENT_RUNS_LIMIT as i64)],
	)
}

/// One compaction run: renders the older messages into the prompt, asks the
/// compaction model once, and stores the record. The tail passes through
/// untouched. The tier picks the prompt and effort; the provider and model
/// follow the account's run-tasks-locally setting (`resolve_task_model`).
async fn compact_conversation(
	ctx: &CompactionContext,
	conversation: &Conversation,
	older: &[Message],
	tail: &[Message],
	tokens_before: EstimatedTokens,
	previous: Option<&Compaction>,
	tier: CompactionTier,
) -> Result<Compaction> {
	let (provider, model) = resolve_task_model(
		&ctx.db,
		conversation.user_id,
		&conversation.provider,
		conversation.model.clone(),
	)?;
	let api_key = load_key_or_empty(&ctx.db, conversation.user_id, &provider)?;
	let zero_retention = provider_zero_retention(&ctx.db, &provider)?;
	let client = RegisteredProvider::for_id(&provider, &api_key, ctx.local_models_url.as_ref())?;

	let mut input = String::new();
	if let Some(previous) = previous {
		// Re-compaction: the previous summary is an input like any other;
		// its ANCHORS must reappear and open threads survive.
		input.push_str(
			"## Previous summary (fold in; keep the ANCHORS verbatim, never drop a still-open thread)\n\n",
		);
		input.push_str(previous.summary.as_str());
		input.push_str("\n\n## Older messages\n\n");
	}
	input.push_str(&render_messages(older));

	let request = ChatRequest {
		model: model.to_string(),
		messages: vec![ChatMessage::system(tier.prompt()), ChatMessage::user(input)],
		tools: Vec::new(),
		effort: tier.effort(),
		zero_retention,
		session_id: Some(session_id(&conversation.id)),
	};

	let mut stream = client.stream_chat(request).await?;
	let mut text = String::new();
	while let Some(event) = stream.next().await {
		match event {
			ProviderEvent::Delta(delta) => text.push_str(&delta),
			ProviderEvent::Done {
				usage,
				..
			} => {
				if let Some(usage) = usage
					&& let Err(e) = usage_accounting::record_task_usage(
						&ctx.db,
						conversation.user_id,
						&provider,
						&model,
						TaskType::Compaction,
						&usage,
					) {
					tracing::warn!(
						"record compaction usage (conversation {}): {e}",
						conversation.id
					);
				}
				break;
			},
			ProviderEvent::Error(error) => return Err(Error::Provider(error)),
			_ => {},
		}
	}

	let raw: RawSummary = serde_json::from_str(normalize_json(&text)).map_err(|e| {
		Error::Chat(format!(
			"compaction reply was not the expected JSON at {}",
			json_error_location(&e)
		))
	})?;
	// An all-blank reply is a refusal or a degenerate model, not a summary:
	// storing the bare template would block the next real run ("nothing new"
	// compares created_at against updated_at), so it fails the run instead.
	if raw.is_blank() {
		return Err(Error::Chat("compaction reply had no content".to_string()));
	}
	let summary = CompactionSummary::try_new(&raw.summary_text())?;
	let tokens_after =
		EstimatedTokens::new(estimate_tokens(tail).value() + est_tokens_str(summary.as_str()));
	let compaction = Compaction::try_new(
		conversation.id,
		summary,
		raw.key_moments,
		tokens_before,
		tokens_after,
		model,
		// The last summarized message: the boundary send time clamps its
		// recency window to.
		older.last().map(|message| message.id),
	)?;

	let inserted = ctx.db.execute(
		COMPACTIONS_INSERT,
		vec![
			DbValue::Text(compaction.id.to_string()),
			DbValue::Text(compaction.conversation_id.to_string()),
			DbValue::Text(compaction.summary.as_str().to_string()),
			DbValue::Text(compaction.key_moments_json()?),
			DbValue::Integer(compaction.tokens_before.value() as i64),
			DbValue::Integer(compaction.tokens_after.value() as i64),
			DbValue::Text(compaction.model.to_string()),
			compaction.covered_through.map_or(DbValue::Null, |id| DbValue::Text(id.to_string())),
			DbValue::Text(compaction.created_at.to_rfc3339()),
			DbValue::Text(conversation.user_id.to_string()),
		],
	)?;
	if inserted != 1 {
		return Err(Error::NotFound("conversation not found".to_string()));
	}
	Ok(compaction)
}

// --- History injection ---

/// Where the verbatim tail starts for the next send: the row's recorded
/// boundary (`covered_through`), else the default recency window. The
/// run-time window cannot be re-derived identically, so the row carries the
/// boundary.
fn tail_start(history: &[Message], compaction: &Compaction) -> usize {
	match compaction.covered_through {
		Some(covered) => history
			.iter()
			.position(|message| message.id == covered)
			.map_or(recency_start(history, RECENCY_TURNS), |covered_idx| covered_idx + 1),
		None => recency_start(history, RECENCY_TURNS),
	}
}

/// The provider-facing history for the next turn: with a compaction, the
/// summary system message stands in for everything before the recency
/// window, which follows verbatim (so cached prefixes stay valid: system
/// prompt, summary, tail). Without one, the full history — the current
/// behavior.
pub fn get_compacted_history(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	conversation_id: ConversationId,
	current_message_id: Option<ChatMessageId>,
) -> Result<Vec<ChatMessage>> {
	let compaction: Option<Compaction> = db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;

	let mut history: Vec<Message> = db.get_records(
		MESSAGES_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;
	attach_rows(db, user_id, conversation_id, &mut history)?;

	match compaction {
		None => history
			.iter()
			.map(|m| to_chat_message(m, data_dir, user_id, current_message_id == Some(m.id)))
			.collect(),
		Some(compaction) => {
			let mut messages = vec![ChatMessage::system(compaction.summary_block())];
			let start = tail_start(&history, &compaction);
			messages.extend(
				history[start..]
					.iter()
					.map(|m| {
						to_chat_message(m, data_dir, user_id, current_message_id == Some(m.id))
					})
					.collect::<Result<Vec<_>>>()?,
			);
			Ok(messages)
		},
	}
}

// --- Threshold math ---

/// The doc's estimate: content chars / 4 over the live message list, plus
/// the tool-call JSON (it is sent to the model). Reasoning is display-only
/// and never counted — it is never sent; attachments are referenced, never
/// inlined.
fn estimate_tokens(messages: &[Message]) -> EstimatedTokens {
	EstimatedTokens::new(
		messages
			.iter()
			.map(|message| {
				message.content.chars().count() as u64
					+ message.tool_calls_json.as_ref().map_or(0, |json| json.chars().count() as u64)
			})
			.sum::<u64>()
			/ EST_CHARS_PER_TOKEN,
	)
}

fn est_tokens_str(text: &str) -> u64 {
	text.chars().count() as u64 / EST_CHARS_PER_TOKEN
}

/// The recency split: the last turns, shrunk until the window fits its
/// share of the model's window, never below one turn.
fn recency_split(history: &[Message], window: u64) -> usize {
	let window_share = (window as f64 * RECENCY_WINDOW_RATIO) as u64;
	let mut turns = RECENCY_TURNS;
	loop {
		let candidate = recency_start(history, turns);
		if turns == 1 || estimate_tokens(&history[candidate..]).value() <= window_share {
			return candidate;
		}
		turns -= 1;
	}
}

/// What the next turn would send under the current compaction state: the
/// full history without a row, else the latest summary plus the tail after
/// its boundary. The raw `messages` estimate never drops — the view does.
fn would_send_estimate(history: &[Message], latest: Option<&Compaction>) -> EstimatedTokens {
	match latest {
		None => estimate_tokens(history),
		Some(latest) => {
			let start = tail_start(history, latest);
			EstimatedTokens::new(
				estimate_tokens(&history[start..]).value()
					+ est_tokens_str(latest.summary.as_str()),
			)
		},
	}
}

/// The index where the recency window starts: the `turns`-th user turn
/// counting back, so the window always begins at a turn boundary (tool
/// results stay attached to their assistant round). Fewer user turns than
/// asked → everything.
fn recency_start(messages: &[Message], turns: usize) -> usize {
	let mut seen = 0;
	for (idx, message) in messages.iter().enumerate().rev() {
		if message.role == ChatRole::User {
			seen += 1;
			if seen == turns {
				return idx;
			}
		}
	}
	0
}

// --- Context window lookup ---

/// The conversation model's context window, read only from the instance
/// settings (filled by the admin picker, including manually for local
/// models). No provider lookup: a missing window disables compaction for the
/// conversation.
fn context_window(db: &Database, conversation: &Conversation) -> Result<Option<ContextWindow>> {
	load_context_window(db, &conversation.provider, &conversation.model)
}

// --- Rendering ---

/// Loads the full message list with attachment metadata. Files are not read:
/// attachments are referenced, never inlined.
fn load_history(
	db: &Database,
	user_id: UserId,
	conversation_id: ConversationId,
) -> Result<Vec<Message>> {
	let mut history: Vec<Message> = db.get_records(
		MESSAGES_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;
	attach_rows(db, user_id, conversation_id, &mut history)?;
	Ok(history)
}

/// Renders the older messages for the summary prompt: tool-call rounds
/// collapse to one line, tool results are head+tail truncated, attachments
/// are referenced not inlined, reasoning never appears. Message ids are
/// prefixed so key-moment `message_ref`s can cite them. Shared with the
/// memory extraction job, which feeds the same raw-message rendering to its
/// own prompt.
pub(crate) fn render_messages(messages: &[Message]) -> String {
	let mut rendered = String::new();
	for message in messages {
		match message.role {
			// System rows are never stored; skip defensively.
			ChatRole::System => continue,
			ChatRole::User => {
				rendered.push_str(&format!("[msg {}] user: {}\n", message.id, message.content));
				for attachment in &message.attachments {
					let name = attachment
						.file_name
						.as_ref()
						.map(|name| format!("{name}, "))
						.unwrap_or_default();
					rendered.push_str(&format!(
						"  [attachment {} ({}{}, {} bytes)]\n",
						attachment.id,
						name,
						attachment.media_type.as_str(),
						attachment.size.value()
					));
				}
			},
			ChatRole::Assistant => {
				if !message.content.trim().is_empty() {
					rendered.push_str(&format!(
						"[msg {}] assistant: {}\n",
						message.id, message.content
					));
				}
				if let Some(json) = &message.tool_calls_json {
					match serde_json::from_str::<Vec<ToolCall>>(json) {
						Ok(calls) if !calls.is_empty() => {
							let requested = calls
								.iter()
								.map(|c| format!("{}({})", c.name, c.arguments_json))
								.collect::<Vec<_>>()
								.join(", ");
							rendered.push_str(&format!(
								"[msg {}] assistant requested {}\n",
								message.id, requested
							));
						},
						// Corrupt stored data degrades to an unreadable round instead
						// of failing the whole compaction.
						_ => rendered
							.push_str(&format!("[msg {}] (tool calls unreadable)\n", message.id)),
					}
				}
			},
			ChatRole::Tool => {
				rendered
					.push_str(&format!("  → result: {}\n", truncate_tool_result(&message.content)));
			},
		}
	}
	rendered
}

/// Head + tail truncation, sized by the doc's 512-token rule.
fn truncate_tool_result(content: &str) -> String {
	let max_chars = (TOOL_RESULT_TOKENS * EST_CHARS_PER_TOKEN) as usize;
	let count = content.chars().count();
	if count <= max_chars {
		return content.to_string();
	}
	let keep = max_chars / 2;
	let head: String = content.chars().take(keep).collect();
	let tail: String = content.chars().skip(count - keep).collect();
	format!("{head}\n[…]\n{tail}")
}

/// Models occasionally wrap JSON in code fences despite the instruction;
/// peel them before parsing.
fn normalize_json(raw: &str) -> &str {
	let text = raw.trim();
	let stripped = match text.strip_prefix("```") {
		Some(rest) => rest.strip_prefix("json").unwrap_or(rest),
		None => return text,
	};
	let stripped = stripped.trim();
	stripped.strip_suffix("```").unwrap_or(stripped).trim()
}

// --- Reply parsing ---

/// The model's reply, parsed at the boundary: every section optional, extra
/// fields ignored.
#[derive(Debug, Deserialize)]
struct RawSummary {
	#[serde(default)]
	goal: String,
	#[serde(default)]
	constraints: String,
	#[serde(default)]
	decisions: String,
	#[serde(default)]
	artifacts: String,
	#[serde(default)]
	open: String,
	#[serde(default)]
	anchors: String,
	#[serde(default)]
	key_moments: Vec<KeyMoment>,
}

impl RawSummary {
	/// Re-assembles the fixed template: the model's output is data, not
	/// prose to store verbatim.
	fn summary_text(&self) -> String {
		format!(
			"GOAL: {}\nCONSTRAINTS: {}\nDECISIONS: {}\nARTIFACTS: {}\nOPEN: {}\nANCHORS: {}",
			self.goal.trim(),
			self.constraints.trim(),
			self.decisions.trim(),
			self.artifacts.trim(),
			self.open.trim(),
			self.anchors.trim(),
		)
	}

	/// Whether the reply carries no content at all: every section blank and
	/// not a single moment. The empty-text moment filter and the cap live in
	/// `Compaction::try_new`.
	fn is_blank(&self) -> bool {
		self.key_moments.is_empty()
			&& [
				&self.goal,
				&self.constraints,
				&self.decisions,
				&self.artifacts,
				&self.open,
				&self.anchors,
			]
			.iter()
			.all(|section| section.trim().is_empty())
	}
}

#[cfg(test)]
#[path = "compaction.test.rs"]
mod tests;
