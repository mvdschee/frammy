-- Durable purge jobs for deleted conversations, artifacts, and project folders.
-- One row per (kind, target_id) tracks the current deletion generation:
-- enqueue mints a fresh generation and sets the job pending, restore cancels a
-- pending job, and the purge pass claims pending work into purging before
-- touching the filesystem. A retryable filesystem failure leaves the job
-- purging with attempts/last_error; final DB deletion rechecks the generation
-- and removes the job in the same transaction.
CREATE TABLE purge_jobs (
	kind TEXT NOT NULL,
	target_id TEXT NOT NULL,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	generation TEXT NOT NULL,
	state TEXT NOT NULL,
	attempts INTEGER NOT NULL DEFAULT 0,
	last_error TEXT,
	created_at TEXT NOT NULL,
	started_at TEXT,
	updated_at TEXT NOT NULL,
	PRIMARY KEY (kind, target_id)
);
CREATE INDEX idx_purge_jobs_state ON purge_jobs (state, kind);

-- Backfill: rows deleted before this migration keep their deletion timestamp
-- and get a fresh generation so the purge pass can reclaim their folders and
-- rows under the durable state machine.
INSERT INTO purge_jobs (kind, target_id, user_id, generation, state, attempts, last_error, created_at, started_at, updated_at)
SELECT 'conversation', id, user_id, lower(hex(randomblob(16))), 'pending', 0, NULL, deleted_at, NULL, deleted_at
FROM conversations WHERE deleted_at IS NOT NULL;

INSERT INTO purge_jobs (kind, target_id, user_id, generation, state, attempts, last_error, created_at, started_at, updated_at)
SELECT 'artifact', id, user_id, lower(hex(randomblob(16))), 'pending', 0, NULL, deleted_at, NULL, deleted_at
FROM artifacts WHERE deleted_at IS NOT NULL;
