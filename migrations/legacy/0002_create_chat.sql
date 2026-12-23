-- Times are RFC-3339 TEXT; role is TEXT via ChatRole::as_str.
CREATE TABLE conversations (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL,
	title TEXT,
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
CREATE INDEX idx_conversations_user ON conversations (user_id);

CREATE TABLE messages (
	id TEXT PRIMARY KEY,
	conversation_id TEXT NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
	role TEXT NOT NULL,
	content TEXT NOT NULL,
	-- tool role: the tool call this message answers
	tool_call_id TEXT,
	-- assistant role: JSON array of tool calls [{id, name, arguments_json}]
	tool_calls_json TEXT,
	created_at TEXT NOT NULL
);
CREATE INDEX idx_messages_conversation ON messages (conversation_id, created_at);
