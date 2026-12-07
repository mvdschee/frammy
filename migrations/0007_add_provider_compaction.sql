-- The compacting model per provider: compacts long conversations and
-- generates titles via the conversation's own provider. NULL = the
-- conversation's model is used. Replaces the global `instance_settings`
-- scalar, which was requested from whichever provider the conversation
-- used and could name a model that provider does not serve.
ALTER TABLE provider_settings ADD COLUMN compaction_model TEXT;
