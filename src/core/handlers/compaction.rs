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
			chat::{attach_rows, to_chat_message},
			instance_settings::{list_models, load_compaction_model, provider_zero_retention},
			providers::load_key_or_empty,
			user_settings::background_compaction,
		},
		models::{
			auth::UserId,
			chat::{ChatRole, Conversation, ConversationId, Message},
			compaction::{Compaction, CompactionSummary, EstimatedTokens, KeyMoment},
			config::{DataDir, LocalModelsUrl},
		},
		prompts,
	},
	repository::{
		CacheRepository, Database, DbValue,
		schemas::{
			COMPACTIONS_INSERT, COMPACTIONS_LATEST_BY_CONVERSATION,
			CONVERSATIONS_LIST_COMPACTION_CANDIDATES, CONVERSATIONS_RETURNS_INC,
			MESSAGES_LIST_BY_CONVERSATION,
		},
	},
	services::providers::{
		ChatMessage, ChatRequest, Provider, ProviderEvent, RegisteredProvider, ToolCall,
	},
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

/// Soft cap on the estimated budget share: below it, do nothing — the
/// cheapest token is the one never sent.
pub const SOFT_CAP_RATIO: f64 = 0.70;

/// Response reserve: 20% of the window, floored at 4k tokens.
pub const RESPONSE_RESERVE_RATIO: f64 = 0.20;
pub const RESPONSE_RESERVE_MIN_TOKENS: u64 = 4_000;

/// System prompt, tool definitions and summary template overhead. The doc's
/// example value; to be measured once the tool schemas are fixed.
pub const SYSTEM_PROMPT_ALLOWANCE_TOKENS: u64 = 3_000;

/// The recency window: the last 6 turns, or the last quarter of the budget,
/// whichever is smaller. Passes through verbatim on both paths.
pub const RECENCY_TURNS: usize = 6;
pub const RECENCY_BUDGET_RATIO: f64 = 0.25;

/// The doc-approved estimate until a provider tokenizer exists.
pub const EST_CHARS_PER_TOKEN: u64 = 4;

/// Tool results are truncated to head + tail before they enter the summary
/// prompt; the middle of a long payload rarely decides anything.
pub const TOOL_RESULT_TOKENS: u64 = 512;

/// Context windows barely move: cache the per-model listing for a day.
pub const CONTEXT_WINDOW_CACHE_SECS: u64 = 24 * 60 * 60;

/// A miss ("no window") is cached for an hour: a local model that gains a
/// window should not stay compaction-disabled for a day.
pub const CONTEXT_WINDOW_MISS_CACHE_SECS: u64 = 60 * 60;

/// Everything the scheduler job needs. Built once at startup.
#[derive(Clone)]
pub struct CompactionContext {
	pub db: Arc<Database>,
	pub cache: Arc<CacheRepository>,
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
	db.execute(CONVERSATIONS_RETURNS_INC, vec![DbValue::Text(conversation.id.to_string())])?;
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

	for conversation in candidates {
		if let Err(e) = compact_if_eligible(&ctx, &conversation).await {
			tracing::warn!("background compaction (conversation {}): {e}", conversation.id);
		}
	}
	Ok(())
}

/// Runs the gates in order — owner opt-in, nothing-new, budget — and
/// compacts the conversation when all of them pass.
async fn compact_if_eligible(ctx: &CompactionContext, conversation: &Conversation) -> Result<()> {
	// The owner's choice comes first: off means no summarization call is
	// ever made, whatever the token count says.
	if !background_compaction(&ctx.db, conversation.user_id)?.on() {
		tracing::debug!(
			"background compaction (conversation {}): the owner has not enabled it",
			conversation.id
		);
		return Ok(());
	}

	let latest: Option<Compaction> = ctx.db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![DbValue::Text(conversation.id.to_string())],
	)?;
	// Nothing new since the last run: already compacted in this state.
	if latest.as_ref().is_some_and(|c| c.created_at >= conversation.updated_at) {
		tracing::debug!(
			"background compaction (conversation {}): nothing new since the last run",
			conversation.id
		);
		return Ok(());
	}

	let budget = match context_window(ctx, conversation).await? {
		Some(window) => budget_tokens(window),
		None => {
			tracing::debug!(
				"background compaction (conversation {}): {} has no context window; skipping",
				conversation.id,
				conversation.model
			);
			return Ok(());
		},
	};

	let history = load_history(&ctx.db, conversation.id)?;
	let estimated = estimate_tokens(&history);
	let soft_cap = (budget.value() as f64 * SOFT_CAP_RATIO) as u64;
	if estimated.value() < soft_cap {
		tracing::debug!(
			"background compaction (conversation {}): ~{} tokens, under the soft cap of {}",
			conversation.id,
			estimated.value(),
			soft_cap
		);
		return Ok(());
	}

	// Recency window: the last turns, shrunk until it fits the budget share,
	// never below one turn (the live question is never summarized).
	let budget_share = (budget.value() as f64 * RECENCY_BUDGET_RATIO) as u64;
	let mut turns = RECENCY_TURNS;
	let start = loop {
		let candidate = recency_start(&history, turns);
		if turns == 1 || estimate_tokens(&history[candidate..]).value() <= budget_share {
			break candidate;
		}
		turns -= 1;
	};

	if start == 0 {
		// Nothing older than the recency window: the estimate must include
		// the summary overhead allowance, not the messages.
		tracing::debug!(
			"background compaction (conversation {}): nothing older than the recency window",
			conversation.id
		);
		return Ok(());
	}

	let compaction = compact_conversation(
		ctx,
		conversation,
		&history[..start],
		&history[start..],
		estimated,
		latest.as_ref(),
	)
	.await?;

	tracing::info!(
		"background compaction (conversation {}): ~{} → ~{} tokens via {}",
		conversation.id,
		compaction.tokens_before.value(),
		compaction.tokens_after.value(),
		compaction.model
	);
	Ok(())
}

/// One compaction run: renders the older messages into the prompt, asks the
/// compaction model once, and stores the record. The tail passes through
/// untouched.
async fn compact_conversation(
	ctx: &CompactionContext,
	conversation: &Conversation,
	older: &[Message],
	tail: &[Message],
	tokens_before: EstimatedTokens,
	previous: Option<&Compaction>,
) -> Result<Compaction> {
	let model = load_compaction_model(&ctx.db, &conversation.provider)?
		.unwrap_or_else(|| conversation.model.clone());
	let api_key = load_key_or_empty(&ctx.db, conversation.user_id, &conversation.provider)?;
	let zero_retention = provider_zero_retention(&ctx.db, &conversation.provider)?;
	let provider = RegisteredProvider::for_id(
		&conversation.provider,
		&api_key,
		ctx.local_models_url.as_ref(),
	)?;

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
		messages: vec![ChatMessage::system(prompts::COMPACTION_QUALITY), ChatMessage::user(input)],
		tools: Vec::new(),
		effort: None,
		zero_retention,
	};

	let mut stream = provider.stream_chat(request).await?;
	let mut text = String::new();
	while let Some(event) = stream.next().await {
		match event {
			ProviderEvent::Delta(delta) => text.push_str(&delta),
			ProviderEvent::Done {
				..
			} => break,
			ProviderEvent::Error(message) => return Err(Error::Chat(message)),
			_ => {},
		}
	}

	let raw: RawSummary = serde_json::from_str(normalize_json(&text))
		.map_err(|e| Error::Chat(format!("compaction reply was not the expected JSON: {e}")))?;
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

	ctx.db.execute(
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
		],
	)?;
	Ok(compaction)
}

// --- History injection ---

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
) -> Result<Vec<ChatMessage>> {
	let compaction: Option<Compaction> = db.get_record(
		COMPACTIONS_LATEST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string())],
	)?;

	let mut history: Vec<Message> = db.get_records(
		MESSAGES_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string())],
	)?;
	attach_rows(db, conversation_id, &mut history)?;

	match compaction {
		None => history.iter().map(|m| to_chat_message(m, data_dir, user_id)).collect(),
		Some(compaction) => {
			let mut messages = vec![ChatMessage::system(compaction.summary_block())];
			// The window never reaches back into the summarized range: the
			// row records the last covered message, and the run-time window
			// (shrunk to the budget) cannot be re-derived identically here.
			let start = match compaction.covered_through {
				Some(covered) => history
					.iter()
					.position(|message| message.id == covered)
					.map_or(recency_start(&history, RECENCY_TURNS), |covered_idx| covered_idx + 1),
				None => recency_start(&history, RECENCY_TURNS),
			};
			messages.extend(
				history[start..]
					.iter()
					.map(|m| to_chat_message(m, data_dir, user_id))
					.collect::<Result<Vec<_>>>()?,
			);
			Ok(messages)
		},
	}
}

// --- Budget math ---

/// budget = context_window − response_reserve − system_prompt_overhead.
fn budget_tokens(window: u64) -> EstimatedTokens {
	let reserve =
		((window as f64 * RESPONSE_RESERVE_RATIO) as u64).max(RESPONSE_RESERVE_MIN_TOKENS);
	EstimatedTokens::new(
		window.saturating_sub(reserve).saturating_sub(SYSTEM_PROMPT_ALLOWANCE_TOKENS),
	)
}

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

/// The conversation model's context window, cached per provider+model: the
/// listing is a network call and windows barely move. `None` (models without
/// a window, e.g. local ones) disables compaction for the conversation.
async fn context_window(
	ctx: &CompactionContext,
	conversation: &Conversation,
) -> Result<Option<u64>> {
	let key = format!("ctx-window:{}:{}", conversation.provider, conversation.model);
	if let Some(cached) = ctx.cache.get(&key)? {
		return Ok(parse_window(&cached));
	}

	let api_key = load_key_or_empty(&ctx.db, conversation.user_id, &conversation.provider)?;
	let models =
		list_models(&conversation.provider, Some(&api_key), ctx.local_models_url.as_ref()).await?;
	let window =
		models.iter().find(|m| m.id == conversation.model.as_str()).and_then(|m| m.context_length);

	let (cached, ttl) = match window {
		Some(window) => (window.to_string(), CONTEXT_WINDOW_CACHE_SECS),
		None => ("none".to_string(), CONTEXT_WINDOW_MISS_CACHE_SECS),
	};
	ctx.cache.set(&key, &cached, ttl)?;
	Ok(window)
}

fn parse_window(cached: &str) -> Option<u64> {
	match cached.trim() {
		"none" => None,
		other => other.parse().ok(),
	}
}

// --- Rendering ---

/// Loads the full message list with attachment metadata. Files are not read:
/// attachments are referenced, never inlined.
fn load_history(db: &Database, conversation_id: ConversationId) -> Result<Vec<Message>> {
	let mut history: Vec<Message> = db.get_records(
		MESSAGES_LIST_BY_CONVERSATION,
		vec![DbValue::Text(conversation_id.to_string())],
	)?;
	attach_rows(db, conversation_id, &mut history)?;
	Ok(history)
}

/// Renders the older messages for the summary prompt: tool-call rounds
/// collapse to one line, tool results are head+tail truncated, attachments
/// are referenced not inlined, reasoning never appears. Message ids are
/// prefixed so key-moment `message_ref`s can cite them.
fn render_messages(messages: &[Message]) -> String {
	let mut rendered = String::new();
	for message in messages {
		match message.role {
			// System rows are never stored; skip defensively.
			ChatRole::System => continue,
			ChatRole::User => {
				rendered.push_str(&format!("[msg {}] user: {}\n", message.id, message.content));
				for attachment in &message.attachments {
					rendered.push_str(&format!(
						"  [attachment {} ({}, {} bytes)]\n",
						attachment.id,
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
