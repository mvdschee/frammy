-- Sidebar organization: a group is a plain named folder of chats (no shared
-- state); a project is a shared context container (instruction + shared
-- working folder). A chat is in at most one of group or project.
CREATE TABLE chat_groups (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL,
	name TEXT NOT NULL,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
CREATE INDEX idx_chat_groups_user ON chat_groups (user_id);

CREATE TABLE projects (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL,
	title TEXT NOT NULL,
	-- short summary shown under the project title; '' = none
	description TEXT NOT NULL DEFAULT '',
	-- project-level system instruction; '' = fall back to the account's
	instruction TEXT NOT NULL DEFAULT '',
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
CREATE INDEX idx_projects_user ON projects (user_id);

ALTER TABLE conversations ADD COLUMN group_id TEXT;
ALTER TABLE conversations ADD COLUMN project_id TEXT;
CREATE INDEX idx_conversations_group ON conversations (group_id);
CREATE INDEX idx_conversations_project ON conversations (project_id);
