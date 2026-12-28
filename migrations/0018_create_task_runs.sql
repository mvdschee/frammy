-- Background task run log: one row per unit of work a periodic job did for
-- an account (a compaction, a purge pass, a memory extraction). Admin-only
-- insight into what ran for whom; the purge tick prunes rows past the
-- retention window.
CREATE TABLE task_runs (
	id INTEGER PRIMARY KEY,
	task TEXT NOT NULL,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	ran_at TEXT NOT NULL,
	detail TEXT,
	error TEXT
);

CREATE INDEX idx_task_runs_id ON task_runs (id);
