-- Uploaded attachments are no longer images only: files keep their original
-- upload name so the chat can show and download them by name. Old image rows
-- keep '' and fall back to an id-based name.
ALTER TABLE message_attachments ADD COLUMN file_name TEXT NOT NULL DEFAULT '';
