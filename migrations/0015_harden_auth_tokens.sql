-- Refresh-token rotation history: a consumed row stays until it expires or
-- its session is deleted, so presenting a rotated token again is
-- distinguishable from an unknown token and can revoke the session.
ALTER TABLE refresh_tokens ADD COLUMN consumed_at TEXT;

-- Absolute session lifetime: refresh slides expires_at up to this cap, never
-- past it. Existing sessions cap at created_at + 30 days (keep in sync with
-- SESSION_ABSOLUTE_TTL_DAYS).
ALTER TABLE user_sessions ADD COLUMN absolute_expires_at TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z';
UPDATE user_sessions SET absolute_expires_at = strftime('%Y-%m-%dT%H:%M:%SZ', created_at, '+30 days');

-- One active password reset token per account, hash only, bound to the
-- session generation it was issued under.
CREATE TABLE password_reset_tokens (
	user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
	token_hash TEXT NOT NULL UNIQUE,
	session_version INTEGER NOT NULL,
	expires_at TEXT NOT NULL,
	created_at TEXT NOT NULL
);
