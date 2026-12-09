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
	PRIMARY KEY (message_id, id)
);
CREATE INDEX idx_message_attachments_conversation ON message_attachments (conversation_id);
