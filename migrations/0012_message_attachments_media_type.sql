-- Sniffed media type of the stored attachment file, written at send time
-- alongside the row. Drives the on-disk file name extension and the
-- Content-Type when serving; empty for rows predating this column.
ALTER TABLE message_attachments ADD COLUMN media_type TEXT NOT NULL DEFAULT '';
