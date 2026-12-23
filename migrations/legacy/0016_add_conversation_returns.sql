-- How many times the user came back to a conversation later (a send after
-- the idle threshold), the signal background compaction gates on: only
-- conversations that keep getting resumed are worth compacting.
ALTER TABLE conversations ADD COLUMN returns INTEGER NOT NULL DEFAULT 0;
