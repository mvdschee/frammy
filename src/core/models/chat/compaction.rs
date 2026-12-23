//! Compaction records: one row per background compaction run, the summary
//! that stands in for the older messages plus the key moments the model
//! extracted. Raw messages are never touched; the latest row per
//! conversation wins.

use crate::{
	Error, Result,
	core::models::{
		chat::conversations::{ChatMessageId, ConversationId},
		settings::{AllowedModel, ContextWindow},
	},
	id_newtype,
	repository::row::{row_datetime, row_uuid},
	utils::json_error_location,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

id_newtype!(
	/// One compaction run's row id.
	CompactionId
);

/// The chat-UI compaction status for one conversation: what the next turn
/// would send under the current compaction state (the raw message list never
/// shrinks — the sent view does), and whether the manual "compact now" button
/// should show. The comparison runs against the model's full context window,
/// the way other tools show context usage. `context_window` is `None` when
/// the model has no saved window: compaction is then unavailable, not merely
/// unneeded. `hard_capped` is the gate the next send enforces (90% of the
/// window, the same ruler the chat UI's donut shows): the UI blocks the
/// composer on it.
#[derive(Debug, Serialize)]
pub struct CompactionStatus {
	pub conversation_id: ConversationId,
	pub estimated_tokens: EstimatedTokens,
	pub context_window: Option<ContextWindow>,
	pub suggested: bool,
	pub hard_capped: bool,
	pub latest: Option<Compaction>,
}

/// At most 8 moments per compaction; more and the flags stop being signals.
/// Enforced in this type so every construction path keeps the cap, not just
/// the one that happens to remember it.
pub const MAX_KEY_MOMENTS: usize = 8;

/// The summary document: the fixed template sections, non-empty. Construction
/// is the validation.
#[derive(Debug, Clone, Serialize)]
pub struct CompactionSummary(String);

impl CompactionSummary {
	pub fn try_new(raw: &str) -> Result<Self> {
		let summary = raw.trim();
		if summary.is_empty() {
			return Err(Error::Chat("compaction summary must not be empty".to_string()));
		}
		Ok(Self(summary.to_string()))
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}
}

/// The closed set of key-moment kinds. A new kind invalidates stored
/// moments; an unknown kind from a model degrades to `Other` instead of
/// failing the compaction.
#[derive(Debug, Clone, PartialEq)]
pub enum MomentKind {
	Decision,
	Constraint,
	Preference,
	Artifact,
	Open,
	/// A kind invented after this build; kept, not a parse failure.
	Other(String),
}

impl MomentKind {
	fn parse(raw: &str) -> Self {
		match raw {
			"decision" => Self::Decision,
			"constraint" => Self::Constraint,
			"preference" => Self::Preference,
			"artifact" => Self::Artifact,
			"open" => Self::Open,
			other => Self::Other(other.to_string()),
		}
	}

	fn as_str(&self) -> &str {
		match self {
			Self::Decision => "decision",
			Self::Constraint => "constraint",
			Self::Preference => "preference",
			Self::Artifact => "artifact",
			Self::Open => "open",
			Self::Other(kind) => kind,
		}
	}
}

impl Serialize for MomentKind {
	fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
		serializer.serialize_str(self.as_str())
	}
}

impl<'de> Deserialize<'de> for MomentKind {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
		let kind = String::deserialize(deserializer)?;
		Ok(Self::parse(&kind))
	}
}

impl std::fmt::Display for MomentKind {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}", self.as_str())
	}
}

/// One flagged moment: what the conversation decided, constrained, preferred,
/// built or left open, traced back to the message it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyMoment {
	pub kind: MomentKind,
	/// One sentence; numbers, paths and versions stay verbatim.
	pub text: String,
	/// The message the moment came from. `None` when the model did not cite
	/// a resolvable id: the moment still ships, it just cannot be traced.
	#[serde(default, deserialize_with = "message_ref_opt")]
	pub message_ref: Option<ChatMessageId>,
}

fn message_ref_opt<'de, D: Deserializer<'de>>(
	deserializer: D,
) -> std::result::Result<Option<ChatMessageId>, D::Error> {
	match Option::<String>::deserialize(deserializer)? {
		None => Ok(None),
		Some(raw) => {
			Ok(ChatMessageId::parse(raw.trim()).ok()) // junk degrades to untraceable
		},
	}
}

/// Token estimate for the summary input or output side (chars / 4, the
/// doc-approved estimate until a tokenizer exists). One type for both
/// columns: they are estimates of the same unit, not independently
/// validated values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EstimatedTokens(u64);

impl EstimatedTokens {
	pub const fn new(value: u64) -> Self {
		Self(value)
	}

	pub const fn value(self) -> u64 {
		self.0
	}
}

/// One stored compaction run. `key_moments` is the JSON array column, at
/// most 8 entries.
#[derive(Debug, Clone, Serialize)]
pub struct Compaction {
	pub id: CompactionId,
	pub conversation_id: ConversationId,
	pub summary: CompactionSummary,
	pub key_moments: Vec<KeyMoment>,
	pub tokens_before: EstimatedTokens,
	pub tokens_after: EstimatedTokens,
	pub model: AllowedModel,
	/// The last message the summary covers: the boundary send time clamps
	/// its recency window to, so the verbatim tail never reaches back into
	/// the summarized range.
	pub covered_through: Option<ChatMessageId>,
	pub created_at: DateTime<Utc>,
}

impl Compaction {
	/// Builds the insert-time record: id and timestamp are fresh. The
	/// moment list is capped here: empty texts are dropped (noise) and the
	/// rest truncated to [`MAX_KEY_MOMENTS`] (model overflow, not a data
	/// error).
	pub fn try_new(
		conversation_id: ConversationId,
		summary: CompactionSummary,
		key_moments: Vec<KeyMoment>,
		tokens_before: EstimatedTokens,
		tokens_after: EstimatedTokens,
		model: AllowedModel,
		covered_through: Option<ChatMessageId>,
	) -> Result<Self> {
		let key_moments: Vec<KeyMoment> = key_moments
			.into_iter()
			.filter(|moment| !moment.text.trim().is_empty())
			.take(MAX_KEY_MOMENTS)
			.collect();
		Ok(Self {
			id: CompactionId::new(),
			conversation_id,
			summary,
			key_moments,
			tokens_before,
			tokens_after,
			model,
			covered_through,
			created_at: Utc::now(),
		})
	}

	/// The `key_moments` column's stored JSON.
	pub fn key_moments_json(&self) -> Result<String> {
		serde_json::to_string(&self.key_moments)
			.map_err(|e| Error::Database(format!("serialize key_moments: {e}")))
	}

	/// The summary plus key moments as the fixed system message the model
	/// sees instead of the compacted-away history.
	pub fn summary_block(&self) -> String {
		let mut block = String::from("## Earlier conversation (compacted)\n\n");
		block.push_str(self.summary.as_str());
		if !self.key_moments.is_empty() {
			block.push_str("\n\nKey moments:\n");
			for moment in &self.key_moments {
				block.push_str(&format!("- {}: {}", moment.kind, moment.text));
				if let Some(message_ref) = &moment.message_ref {
					block.push_str(&format!(" (message {message_ref})"));
				}
				block.push('\n');
			}
		}
		block
	}
}

impl TryFrom<&rusqlite::Row<'_>> for Compaction {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		let key_moments: Vec<KeyMoment> =
			serde_json::from_str(&row.get::<_, String>("key_moments")?).map_err(|e| {
				Error::Database(format!(
					"invalid stored key_moments at {}",
					json_error_location(&e)
				))
			})?;

		Ok(Self {
			id: row_uuid(row, "id")?.into(),
			conversation_id: row_uuid(row, "conversation_id")?.into(),
			summary: CompactionSummary::try_new(&row.get::<_, String>("summary")?)?,
			key_moments,
			tokens_before: EstimatedTokens::new(row.get::<_, i64>("tokens_before")?.max(0) as u64),
			tokens_after: EstimatedTokens::new(row.get::<_, i64>("tokens_after")?.max(0) as u64),
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
			// A corrupt stored id degrades to an unclamped window instead of
			// failing every send on the conversation.
			covered_through: row
				.get::<_, Option<String>>("covered_through")?
				.and_then(|raw| ChatMessageId::parse(raw.trim()).ok()),
			created_at: row_datetime(row, "created_at")?,
		})
	}
}

/// One compaction run as the settings status list shows it: which chat, when,
/// and what the window shrank to. The summary itself is internal — the user
/// never reads it here.
#[derive(Debug, Clone, Serialize)]
pub struct CompactionRun {
	pub conversation_id: ConversationId,
	/// The chat's title; `None` while it is still untitled.
	pub conversation_title: Option<String>,
	pub tokens_before: EstimatedTokens,
	pub tokens_after: EstimatedTokens,
	pub model: AllowedModel,
	pub created_at: DateTime<Utc>,
}

impl TryFrom<&rusqlite::Row<'_>> for CompactionRun {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Self {
			conversation_id: row_uuid(row, "conversation_id")?.into(),
			conversation_title: row.get("conversation_title")?,
			tokens_before: EstimatedTokens::new(row.get::<_, i64>("tokens_before")?.max(0) as u64),
			tokens_after: EstimatedTokens::new(row.get::<_, i64>("tokens_after")?.max(0) as u64),
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
			created_at: row_datetime(row, "created_at")?,
		})
	}
}
