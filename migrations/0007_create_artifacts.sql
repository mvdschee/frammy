-- Artifacts: a working item the user owns (v1: a web design). The row holds
-- metadata only; the files live in {data_dir}/{user_id}/artifacts/{id}/, a
-- folder derived from the id and provisioned when the artifact is created.
CREATE TABLE artifacts (
	id TEXT PRIMARY KEY,
	user_id TEXT NOT NULL,
	title TEXT NOT NULL,
	-- validated as `design` in the type layer; design_system and writing are reserved
	kind TEXT NOT NULL,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL,
	-- soft delete: NULL = live, a timestamp = deleted
	deleted_at TEXT
);
CREATE INDEX idx_artifacts_user ON artifacts (user_id);

-- Which artifact a conversation works in; NULL = a plain chat. Many
-- conversations may point at one artifact (one artifact ↔ many chats).
ALTER TABLE conversations ADD COLUMN artifact_id TEXT;
CREATE INDEX idx_conversations_artifact ON conversations (artifact_id);

-- Artifact ↔ artifact links (a design → a design system). Present in the
-- schema now; the API lands with the design-system kind.
CREATE TABLE artifact_links (
	from_id TEXT NOT NULL,
	to_id TEXT NOT NULL,
	created_at TEXT NOT NULL,
	PRIMARY KEY (from_id, to_id)
);
