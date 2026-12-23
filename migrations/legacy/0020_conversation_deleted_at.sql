-- Soft delete for conversations: NULL = live, a timestamp = moved to the
-- 15-second-undo trash. Messages stay in place, so an undo restores the full
-- chat; the background purge removes the whole set after the grace period.
ALTER TABLE conversations ADD COLUMN deleted_at TEXT;
