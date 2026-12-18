-- Context compaction records: the summary, the key moments JSON, and the
-- token accounting of one compaction run. Raw messages are never touched —
-- a compaction is a view transformation, so every row is re-doable and the
-- latest row per conversation wins.
CREATE TABLE conversation_compactions (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    summary TEXT NOT NULL,
    key_moments TEXT NOT NULL,
    tokens_before INTEGER NOT NULL,
    tokens_after INTEGER NOT NULL,
    model TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_compactions_conversation ON conversation_compactions (conversation_id, created_at);
