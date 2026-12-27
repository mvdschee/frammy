-- Per-user session generation: embedded in access, refresh, and preview
-- tokens and compared against the stored users.session_version. A password
-- reset bumps it, invalidating every token minted before without touching the
-- reset-token cache flow.
ALTER TABLE users ADD COLUMN session_version INTEGER NOT NULL DEFAULT 0;

-- Session allowlist: one row per login. Access tokens carry its id as the
-- `sid` claim and only authenticate while this row exists, is unexpired, and
-- matches the user's session version. Logout deletes the row (cascading its
-- refresh tokens) so every access token in that session dies at once.
CREATE TABLE user_sessions (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	session_version INTEGER NOT NULL,
	expires_at TEXT NOT NULL,
	created_at TEXT NOT NULL
);
CREATE INDEX idx_user_sessions_user ON user_sessions (user_id);
CREATE INDEX idx_user_sessions_expires ON user_sessions (expires_at);

-- Refresh tokens carry the generation and session they were issued under.
-- Legacy rows stay NULL and fail closed.
ALTER TABLE refresh_tokens ADD COLUMN session_version INTEGER;
ALTER TABLE refresh_tokens ADD COLUMN session_id TEXT REFERENCES user_sessions(id) ON DELETE CASCADE;
CREATE INDEX idx_refresh_tokens_session ON refresh_tokens (session_id);
