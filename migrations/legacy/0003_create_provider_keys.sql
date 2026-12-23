-- The key is stored as TEXT inside the SQLCipher-encrypted store; it is never
-- returned by the API, only its presence.
CREATE TABLE provider_keys (
	user_id TEXT NOT NULL,
	provider TEXT NOT NULL,
	api_key TEXT NOT NULL,
	updated_at TEXT NOT NULL,
	PRIMARY KEY (user_id, provider)
);
