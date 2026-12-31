-- Private chat (isolated mode): a per-conversation flag. Nothing from a
-- private chat feeds the account memory (the memory job skips it, the
-- memory save tool is refused inside it) and other chats cannot search or
-- read it. Everything else behaves normally; access control stays
-- owner-scoped.
ALTER TABLE conversations ADD COLUMN private INTEGER NOT NULL DEFAULT 0;
