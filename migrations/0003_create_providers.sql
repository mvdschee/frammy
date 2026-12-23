-- The key is stored as TEXT inside the SQLCipher-encrypted store; it is never
-- returned by the API, only its presence.
CREATE TABLE provider_keys (
	user_id TEXT NOT NULL,
	provider TEXT NOT NULL,
	api_key TEXT NOT NULL,
	updated_at TEXT NOT NULL,
	PRIMARY KEY (user_id, provider)
);

-- Result of the admin's per-model verification: one minimal chat request per
-- allowed model, so key and zero-retention policy problems surface before
-- real traffic does. `status` is `ok`, `zdr` (model has no zero-retention
-- endpoints) or `error`; `detail` carries the provider message on failure.
CREATE TABLE model_verifications (
	user_id TEXT NOT NULL,
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	status TEXT NOT NULL,
	detail TEXT,
	verified_at TEXT NOT NULL,
	PRIMARY KEY (user_id, provider, model)
);
