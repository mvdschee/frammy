-- Assistant reasoning (thinking) text, streamed before the reply. Empty for
-- non-reasoning roles; kept so the client can show it after the fact.
ALTER TABLE messages ADD COLUMN reasoning TEXT NOT NULL DEFAULT '';
