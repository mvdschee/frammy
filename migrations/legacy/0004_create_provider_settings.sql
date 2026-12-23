-- Per-user provider configuration: which providers are enabled for new
-- conversations, whether zero retention is required (default ON), and which
-- models are allowed. `instance_settings` holds scalar choices such as the
-- compacting model.
CREATE TABLE provider_settings (
	user_id TEXT NOT NULL,
	provider TEXT NOT NULL,
	enabled INTEGER NOT NULL DEFAULT 0,
	zero_retention INTEGER NOT NULL DEFAULT 1,
	updated_at TEXT NOT NULL,
	PRIMARY KEY (user_id, provider)
);

CREATE TABLE allowed_models (
	user_id TEXT NOT NULL,
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	PRIMARY KEY (user_id, provider, model)
);

CREATE TABLE instance_settings (
	user_id TEXT NOT NULL,
	key TEXT NOT NULL,
	value TEXT NOT NULL,
	PRIMARY KEY (user_id, key)
);
