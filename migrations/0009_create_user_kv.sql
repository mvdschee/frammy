-- Per-user scalar choices as key/value rows: one JSON document per user
-- (key "settings"), mirroring instance_kv. New settings are additive fields
-- of the document, so neither storage nor migrations change.
CREATE TABLE user_kv (
	user_id TEXT NOT NULL,
	key TEXT NOT NULL,
	value TEXT NOT NULL,
	PRIMARY KEY (user_id, key)
);
