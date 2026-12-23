-- Instance-wide choices as key/value rows: the settings document (provider
-- configuration and scalars) lives under the key "settings", writable only by
-- the admin. New settings are additive fields of the document, so neither
-- storage nor migrations change.
CREATE TABLE instance_kv (
	key TEXT NOT NULL PRIMARY KEY,
	value TEXT NOT NULL
);

-- Per-user scalar choices as key/value rows: one JSON document per user
-- (key "settings"), mirroring instance_kv.
CREATE TABLE user_kv (
	user_id TEXT NOT NULL,
	key TEXT NOT NULL,
	value TEXT NOT NULL,
	PRIMARY KEY (user_id, key)
);
