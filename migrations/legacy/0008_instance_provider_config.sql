-- Provider configuration becomes instance-wide: one copy for the whole
-- instance, writable only by the admin. Seeded from the admin account's rows
-- so existing setups keep their configuration; API keys remain per-user.
CREATE TABLE provider_config (
	provider TEXT NOT NULL PRIMARY KEY,
	enabled INTEGER NOT NULL DEFAULT 0,
	zero_retention INTEGER NOT NULL DEFAULT 1,
	compaction_model TEXT,
	updated_at TEXT NOT NULL
);

CREATE TABLE instance_allowed_models (
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	PRIMARY KEY (provider, model)
);

CREATE TABLE instance_kv (
	key TEXT NOT NULL PRIMARY KEY,
	value TEXT NOT NULL
);

-- First admin wins if several exist.
INSERT OR IGNORE INTO provider_config
	SELECT provider, enabled, zero_retention, compaction_model, updated_at
	FROM provider_settings
	WHERE user_id = (SELECT id FROM users WHERE role = 'admin' LIMIT 1);

INSERT OR IGNORE INTO instance_allowed_models
	SELECT provider, model
	FROM allowed_models
	WHERE user_id = (SELECT id FROM users WHERE role = 'admin' LIMIT 1);

INSERT OR IGNORE INTO instance_kv (key, value)
	SELECT key, value
	FROM instance_settings
	WHERE user_id = (SELECT id FROM users WHERE role = 'admin' LIMIT 1);

DROP TABLE allowed_models;
DROP TABLE instance_settings;
DROP TABLE provider_settings;
