-- Invite URLs now expire 7 days after issuance (keep in sync with
-- INVITE_TTL_DAYS in core/handlers/auth.rs). Existing invites get a fresh
-- window at migration time.
ALTER TABLE whitelist ADD COLUMN expires_at TEXT;
UPDATE whitelist SET expires_at = strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now', '+7 days') WHERE expires_at IS NULL;
