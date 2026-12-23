-- Background memory extraction bookkeeping:
--
-- memory_progress is the per-conversation cursor: the last message id the job
-- has folded into the account's memory files, plus that message's created_at
-- so the "messages after the cursor" query needs no rowid.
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

-- Memory compaction bookkeeping: per file, when the compaction round last
-- rewrote it and its byte size then. A file is compacted again only when it
-- grew past that size or the weekly repeat window elapsed, so the job cannot
-- compact the same unchanged file run after run.
CREATE TABLE memory_compactions (
	user_id TEXT NOT NULL,
	path TEXT NOT NULL,
	last_compacted_at TEXT NOT NULL,
	last_size INTEGER NOT NULL,
	compact_count INTEGER NOT NULL,
	PRIMARY KEY (user_id, path)
);

CREATE INDEX idx_memory_compactions_user ON memory_compactions (user_id);
