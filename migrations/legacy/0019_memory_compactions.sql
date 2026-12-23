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
