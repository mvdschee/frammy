-- Invite tokens are emailed/bound to a whitelist row and stored only as a
-- SHA-256 hash. Legacy rows get NULL and cannot register until reinvited.
ALTER TABLE whitelist ADD COLUMN token_hash TEXT;
