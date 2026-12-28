-- Verification failures used to store the raw provider error message, which
-- could echo request content or provider diagnostics. New rows store only a
-- generic safe message (or nothing); clear legacy details in place.
UPDATE model_verifications SET detail = NULL WHERE detail IS NOT NULL;
