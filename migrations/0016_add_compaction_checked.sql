-- Background compaction scheduling cursor: the conversation's updated_at
-- when the scheduler last evaluated it. Stamped after each check so a chat
-- with nothing to do (under the soft cap, no window, owner off) is not
-- re-reported every tick; new activity advances updated_at past it and makes
-- the chat a candidate again.
ALTER TABLE conversations ADD COLUMN compaction_checked_at TEXT;
