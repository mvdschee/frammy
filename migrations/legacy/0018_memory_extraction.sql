-- Background memory extraction and per-task usage accounting.
--
-- usage_events: token and cost rows for model calls that have no message
-- row (background tasks: compaction, titles, instruction gathering, model
-- verification, memory extraction). Chat usage stays on the messages table —
-- the usage report labels those rows "chat" and unions this ledger in.

CREATE TABLE usage_events (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL,
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	task_type TEXT NOT NULL,
	prompt_tokens INTEGER,
	completion_tokens INTEGER,
	cached_tokens INTEGER,
	cost_usd REAL,
	created_at TEXT NOT NULL
);

CREATE INDEX idx_usage_events_user ON usage_events (user_id, created_at);

-- The memory extraction cursor: per conversation, the last message id the
-- job has folded into the account's memory files, plus that message's
-- created_at so the "messages after the cursor" query needs no rowid.
CREATE TABLE memory_progress (
	conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
	user_id TEXT NOT NULL,
	last_message_id TEXT NOT NULL,
	last_message_created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);

CREATE INDEX idx_memory_progress_user ON memory_progress (user_id);

-- One row per account: when the memory extraction job last ran and last
-- succeeded, so the scheduler can skip a failed day and honor the daily /
-- every-few-days cadence.
CREATE TABLE memory_runs (
	user_id TEXT PRIMARY KEY,
	last_success_at TEXT,
	last_attempt_at TEXT NOT NULL,
	last_error TEXT
);
