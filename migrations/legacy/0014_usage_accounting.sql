-- Usage accounting: per-message token and cost columns ride on the assistant
-- rows, frozen at save time. Image generations later store cost with NULL
-- tokens, which is why the columns are per-field nullable.
ALTER TABLE messages ADD COLUMN prompt_tokens INTEGER;
ALTER TABLE messages ADD COLUMN completion_tokens INTEGER;
ALTER TABLE messages ADD COLUMN cached_tokens INTEGER;
ALTER TABLE messages ADD COLUMN cost_usd REAL;

CREATE INDEX idx_messages_created ON messages (created_at);

-- Admin-editable model rates, USD per 1M tokens. `manual = 1` rows are admin
-- overrides that refreshes never clobber; seeded rows keep `manual = 0`.
CREATE TABLE model_pricing (
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	prompt REAL,
	completion REAL,
	cache_read REAL,
	cache_write REAL,
	manual INTEGER NOT NULL DEFAULT 0,
	updated_at TEXT NOT NULL,
	PRIMARY KEY (provider, model)
);
