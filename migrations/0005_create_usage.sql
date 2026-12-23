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

-- Usage accounting for model calls that have no message row (background
-- tasks: compaction, titles, instruction gathering, model verification,
-- memory extraction). Chat usage stays on the messages table — the usage
-- report labels those rows "chat" and unions this ledger in.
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
