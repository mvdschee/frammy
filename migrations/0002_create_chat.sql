-- Times are RFC-3339 TEXT; role is TEXT via ChatRole::as_str.
CREATE TABLE conversations (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL,
	title TEXT,
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	-- per-conversation reasoning effort; NULL = the provider's default
	effort TEXT,
	-- how many times the user came back later (a send after the idle
	-- threshold), the signal background compaction gates on
	returns INTEGER NOT NULL DEFAULT 0,
	-- soft delete: NULL = live, a timestamp = moved to the undo trash. Messages
	-- stay in place so an undo restores the full chat; the background purge
	-- removes the whole set after the grace period.
	deleted_at TEXT,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
CREATE INDEX idx_conversations_user ON conversations (user_id);

CREATE TABLE messages (
	id TEXT PRIMARY KEY,
	conversation_id TEXT NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
	role TEXT NOT NULL,
	content TEXT NOT NULL,
	-- assistant reasoning (thinking) text, streamed before the reply; empty
	-- for non-reasoning roles, kept so the client can show it after the fact
	reasoning TEXT NOT NULL DEFAULT '',
	-- tool role: the tool call this message answers
	tool_call_id TEXT,
	-- assistant role: JSON array of tool calls [{id, name, arguments_json}]
	tool_calls_json TEXT,
	created_at TEXT NOT NULL,
	-- usage accounting, frozen at save time; per-field nullable because
	-- token-less generations store cost only
	prompt_tokens INTEGER,
	completion_tokens INTEGER,
	cached_tokens INTEGER,
	cost_usd REAL
);
CREATE INDEX idx_messages_conversation ON messages (conversation_id, created_at);
CREATE INDEX idx_messages_created ON messages (created_at);

-- Image attachments for a message, joined through message_id → messages.id.
-- Rows are inserted at send time, when the message row exists; deleting a
-- message cascades to its attachments. Files live outside the store in the
-- conversation's tool workspace under
-- {data_dir}/{user}/workspaces/{conversation_id}/attachments/.
CREATE TABLE message_attachments (
	message_id TEXT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
	id TEXT NOT NULL,
	user_id TEXT NOT NULL,
	conversation_id TEXT NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
	-- stored bytes of the attachment file
	size INTEGER NOT NULL,
	created_at TEXT NOT NULL,
	-- sniffed media type of the stored file, written at send time; drives the
	-- on-disk extension and the served Content-Type
	media_type TEXT NOT NULL DEFAULT '',
	PRIMARY KEY (message_id, id)
);
CREATE INDEX idx_message_attachments_conversation ON message_attachments (conversation_id);

-- Context compaction records: the summary, the key moments JSON, and the
-- token accounting of one compaction run. Raw messages are never touched —
-- a compaction is a view transformation, so every row is re-doable and the
-- latest row per conversation wins.
CREATE TABLE conversation_compactions (
	id TEXT PRIMARY KEY,
	conversation_id TEXT NOT NULL,
	summary TEXT NOT NULL,
	key_moments TEXT NOT NULL,
	tokens_before INTEGER NOT NULL,
	tokens_after INTEGER NOT NULL,
	model TEXT NOT NULL,
	-- last message the summary covers (where the verbatim recency window
	-- starts); send time clamps its window to this boundary
	covered_through TEXT,
	created_at TEXT NOT NULL
);
CREATE INDEX idx_compactions_conversation ON conversation_compactions (conversation_id, created_at);
