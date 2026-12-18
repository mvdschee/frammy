-- The last message the summary covers (the boundary where the verbatim
-- recency window starts). Send time clamps its window to never reach back
-- into the summarized range — a boundary the row otherwise cannot know,
-- because the run-time window is shrunk to the budget and cannot be
-- re-derived identically at send time.
ALTER TABLE conversation_compactions ADD COLUMN covered_through TEXT;
