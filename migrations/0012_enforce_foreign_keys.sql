-- Foreign-key integrity for ownership and relationship rows. SQLite cannot
-- add constraints in place, so each affected table is rebuilt here while
-- foreign-key enforcement is off; db.rs preflights existing orphans before
-- this migration runs and enables PRAGMA foreign_keys=ON afterwards.

CREATE TABLE chat_groups_new (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	name TEXT NOT NULL,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
INSERT INTO chat_groups_new (id, user_id, name, created_at, updated_at)
SELECT id, user_id, name, created_at, updated_at FROM chat_groups;
DROP TABLE chat_groups;
ALTER TABLE chat_groups_new RENAME TO chat_groups;
CREATE INDEX idx_chat_groups_user ON chat_groups (user_id);

CREATE TABLE projects_new (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	title TEXT NOT NULL,
	description TEXT NOT NULL DEFAULT '',
	instruction TEXT NOT NULL DEFAULT '',
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
INSERT INTO projects_new (id, user_id, title, description, instruction, created_at, updated_at)
SELECT id, user_id, title, description, instruction, created_at, updated_at FROM projects;
DROP TABLE projects;
ALTER TABLE projects_new RENAME TO projects;
CREATE INDEX idx_projects_user ON projects (user_id);

CREATE TABLE artifacts_new (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	title TEXT NOT NULL,
	kind TEXT NOT NULL,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL,
	deleted_at TEXT
);
INSERT INTO artifacts_new (id, user_id, title, kind, created_at, updated_at, deleted_at)
SELECT id, user_id, title, kind, created_at, updated_at, deleted_at FROM artifacts;
DROP TABLE artifacts;
ALTER TABLE artifacts_new RENAME TO artifacts;
CREATE INDEX idx_artifacts_user ON artifacts (user_id);

CREATE TABLE artifact_links_new (
	from_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
	to_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
	created_at TEXT NOT NULL,
	PRIMARY KEY (from_id, to_id)
);
INSERT INTO artifact_links_new (from_id, to_id, created_at)
SELECT from_id, to_id, created_at FROM artifact_links;
DROP TABLE artifact_links;
ALTER TABLE artifact_links_new RENAME TO artifact_links;

CREATE TABLE conversations_new (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	title TEXT,
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	effort TEXT,
	returns INTEGER NOT NULL DEFAULT 0,
	deleted_at TEXT,
	artifact_id TEXT REFERENCES artifacts(id) ON DELETE SET NULL,
	group_id TEXT REFERENCES chat_groups(id) ON DELETE SET NULL,
	project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
INSERT INTO conversations_new (id, user_id, title, provider, model, effort, returns, deleted_at, artifact_id, group_id, project_id, created_at, updated_at)
SELECT id, user_id, title, provider, model, effort, returns, deleted_at, artifact_id, group_id, project_id, created_at, updated_at FROM conversations;
DROP TABLE conversations;
ALTER TABLE conversations_new RENAME TO conversations;
CREATE INDEX idx_conversations_user ON conversations (user_id);
CREATE INDEX idx_conversations_group ON conversations (group_id);
CREATE INDEX idx_conversations_project ON conversations (project_id);
CREATE INDEX idx_conversations_artifact ON conversations (artifact_id);

CREATE TABLE message_attachments_new (
	message_id TEXT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
	id TEXT NOT NULL,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	conversation_id TEXT NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
	size INTEGER NOT NULL,
	created_at TEXT NOT NULL,
	media_type TEXT NOT NULL DEFAULT '',
	file_name TEXT NOT NULL DEFAULT '',
	PRIMARY KEY (message_id, id)
);
INSERT INTO message_attachments_new (message_id, id, user_id, conversation_id, size, created_at, media_type, file_name)
SELECT message_id, id, user_id, conversation_id, size, created_at, media_type, file_name FROM message_attachments;
DROP TABLE message_attachments;
ALTER TABLE message_attachments_new RENAME TO message_attachments;
CREATE INDEX idx_message_attachments_conversation ON message_attachments (conversation_id);

CREATE TABLE conversation_compactions_new (
	id TEXT PRIMARY KEY,
	conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
	summary TEXT NOT NULL,
	key_moments TEXT NOT NULL,
	tokens_before INTEGER NOT NULL,
	tokens_after INTEGER NOT NULL,
	model TEXT NOT NULL,
	covered_through TEXT,
	created_at TEXT NOT NULL
);
INSERT INTO conversation_compactions_new (id, conversation_id, summary, key_moments, tokens_before, tokens_after, model, covered_through, created_at)
SELECT id, conversation_id, summary, key_moments, tokens_before, tokens_after, model, covered_through, created_at FROM conversation_compactions;
DROP TABLE conversation_compactions;
ALTER TABLE conversation_compactions_new RENAME TO conversation_compactions;
CREATE INDEX idx_compactions_conversation ON conversation_compactions (conversation_id, created_at);

CREATE TABLE provider_keys_new (
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	provider TEXT NOT NULL,
	api_key TEXT NOT NULL,
	updated_at TEXT NOT NULL,
	PRIMARY KEY (user_id, provider)
);
INSERT INTO provider_keys_new (user_id, provider, api_key, updated_at)
SELECT user_id, provider, api_key, updated_at FROM provider_keys;
DROP TABLE provider_keys;
ALTER TABLE provider_keys_new RENAME TO provider_keys;

CREATE TABLE model_verifications_new (
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	status TEXT NOT NULL,
	detail TEXT,
	verified_at TEXT NOT NULL,
	PRIMARY KEY (user_id, provider, model)
);
INSERT INTO model_verifications_new (user_id, provider, model, status, detail, verified_at)
SELECT user_id, provider, model, status, detail, verified_at FROM model_verifications;
DROP TABLE model_verifications;
ALTER TABLE model_verifications_new RENAME TO model_verifications;

CREATE TABLE user_kv_new (
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	key TEXT NOT NULL,
	value TEXT NOT NULL,
	PRIMARY KEY (user_id, key)
);
INSERT INTO user_kv_new (user_id, key, value)
SELECT user_id, key, value FROM user_kv;
DROP TABLE user_kv;
ALTER TABLE user_kv_new RENAME TO user_kv;

CREATE TABLE usage_events_new (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	provider TEXT NOT NULL,
	model TEXT NOT NULL,
	task_type TEXT NOT NULL,
	prompt_tokens INTEGER,
	completion_tokens INTEGER,
	cached_tokens INTEGER,
	cost_usd REAL,
	created_at TEXT NOT NULL
);
INSERT INTO usage_events_new (id, user_id, provider, model, task_type, prompt_tokens, completion_tokens, cached_tokens, cost_usd, created_at)
SELECT id, user_id, provider, model, task_type, prompt_tokens, completion_tokens, cached_tokens, cost_usd, created_at FROM usage_events;
DROP TABLE usage_events;
ALTER TABLE usage_events_new RENAME TO usage_events;
CREATE INDEX idx_usage_events_user ON usage_events (user_id, created_at);

CREATE TABLE memory_progress_new (
	conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	last_message_id TEXT NOT NULL,
	last_message_created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
INSERT INTO memory_progress_new (conversation_id, user_id, last_message_id, last_message_created_at, updated_at)
SELECT conversation_id, user_id, last_message_id, last_message_created_at, updated_at FROM memory_progress;
DROP TABLE memory_progress;
ALTER TABLE memory_progress_new RENAME TO memory_progress;
CREATE INDEX idx_memory_progress_user ON memory_progress (user_id);

CREATE TABLE memory_runs_new (
	user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
	last_success_at TEXT,
	last_attempt_at TEXT NOT NULL,
	last_error TEXT
);
INSERT INTO memory_runs_new (user_id, last_success_at, last_attempt_at, last_error)
SELECT user_id, last_success_at, last_attempt_at, last_error FROM memory_runs;
DROP TABLE memory_runs;
ALTER TABLE memory_runs_new RENAME TO memory_runs;

CREATE TABLE memory_compactions_new (
	user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	path TEXT NOT NULL,
	last_compacted_at TEXT NOT NULL,
	last_size INTEGER NOT NULL,
	compact_count INTEGER NOT NULL,
	PRIMARY KEY (user_id, path)
);
INSERT INTO memory_compactions_new (user_id, path, last_compacted_at, last_size, compact_count)
SELECT user_id, path, last_compacted_at, last_size, compact_count FROM memory_compactions;
DROP TABLE memory_compactions;
ALTER TABLE memory_compactions_new RENAME TO memory_compactions;
CREATE INDEX idx_memory_compactions_user ON memory_compactions (user_id);
