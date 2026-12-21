//! Attachments: upload, serve, and delete user-uploaded files.

use crate::{
	Error, Result,
	core::{
		handlers::{chat::conversations, filesystem},
		models::{
			auth::UserId,
			chat::conversations::{
				AttachmentId, ConversationId, MediaType, MessageAttachment, StoredBytes,
			},
			config::DataDir,
			filesystem::SafePath,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::image_processing,
};

/// Per-message attachment byte limit, mirrored by the composer's client-side
/// guards. The per-message count cap lives in `models/chat.rs`
/// (`MAX_ATTACHMENTS`), where the send payload validates it.
pub const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;
/// Upload route body limit (a request carries one file plus multipart
/// overhead); comfortably above the per-file cap.
pub const UPLOAD_BODY_LIMIT: usize = 30 * 1024 * 1024;

/// One uploaded attachment, stored on disk in the conversation's workspace.
pub struct SavedAttachment {
	pub id: AttachmentId,
	/// Stored (post-compression) byte count.
	pub size: StoredBytes,
}

/// The bytes of a stored attachment plus the media type to serve them under.
pub struct AttachmentContent {
	pub bytes: Vec<u8>,
	pub media_type: MediaType,
}

/// Processes and stores one uploaded image: decode → EXIF orientation →
/// downscale → JPEG (see `image_processing`), then writes the result to the
/// conversation's workspace (`{data_dir}/{user}/workspaces/{conversation}/
/// attachments/{id}.{ext}`), so the model can reach it again through its
/// workspace tools. Animated GIFs are stored unchanged. Files that are not an
/// allowed image type are rejected, so a stored attachment always has a known
/// media type. Later attachment kinds (documents etc.) skip the processing
/// step but land in the same place.
pub async fn upload_attachment(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	conversation_id: ConversationId,
	raw: Vec<u8>,
) -> Result<SavedAttachment> {
	if raw.len() > MAX_ATTACHMENT_BYTES {
		return Err(Error::Chat(format!(
			"attachment exceeds the {MAX_ATTACHMENT_BYTES}-byte limit"
		)));
	}

	conversations::load_owned_conversation(db, user_id, conversation_id)?;

	// CPU-bound decode/encode: keep it off the async runtime's workers. HEIC
	// (iPhone photos) gets its own named rejection: the image crate cannot
	// decode it, so the user is told what to do instead of guessing.
	let heic = image_processing::is_heic(&raw);
	let processed = tokio::task::spawn_blocking(move || image_processing::process_image(&raw))
		.await
		.map_err(|e| Error::Image(format!("attachment preprocessing: {e}")))?
		.ok_or_else(|| {
			if heic {
				Error::Chat(
					"HEIC images (iPhone photos) are not supported: convert to JPG or PNG"
						.to_string(),
				)
			} else {
				Error::Chat("unsupported image format".to_string())
			}
		})?;

	let id = AttachmentId::new();
	let path = pending_path(data_dir, user_id, conversation_id, id)?;
	// the workspace may not exist yet on the first message: create the whole
	// attachments dir
	filesystem::create_dir(
		&filesystem::parent_dir(&path)
			.ok_or_else(|| Error::FileSystem("attachment path has no parent".to_string()))?,
	)?;
	filesystem::write_file(&path, &processed.bytes)?;

	Ok(SavedAttachment {
		id,
		size: StoredBytes::new(processed.bytes.len() as u64),
	})
}

/// Loads a stored attachment for its owner; another user's id reads as not
/// found (no existence leak). Only sent messages have rows, so pending
/// uploads never serve.
pub fn load_attachment(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	id: AttachmentId,
) -> Result<AttachmentContent> {
	let row: Option<MessageAttachment> =
		db.get_record(schemas::ATTACHMENTS_FIND_BY_ID, vec![DbValue::Text(id.to_string())])?;

	match row {
		Some(row) if row.user_id == user_id => read_stored(data_dir, &row),
		_ => Err(Error::NotFound("attachment not found".to_string())),
	}
}

/// Reads a stored attachment's bytes plus its media type straight off disk,
/// without the serve-route ownership check (used at send time, where the
/// attachment rows were already loaded).
pub fn read_stored(
	data_dir: &DataDir,
	attachment: &MessageAttachment,
) -> Result<AttachmentContent> {
	let path = attachment_path(
		data_dir,
		attachment.user_id,
		attachment.conversation_id,
		attachment.id,
		attachment.media_type,
	)?;
	let bytes = filesystem::read_file(&path)?;

	Ok(AttachmentContent {
		bytes,
		media_type: attachment.media_type,
	})
}

/// Send-time step between upload and the message's attachment row: confirms
/// the pending file exists, sniffs its media type (the upload pipeline
/// already validated it) and renames it to its final `{id}.{ext}` name.
/// Returns the stored byte count and media type for the row.
pub(crate) fn finalize_pending(
	data_dir: &DataDir,
	user_id: UserId,
	conversation_id: ConversationId,
	id: AttachmentId,
) -> Result<(StoredBytes, MediaType)> {
	let pending = pending_path(data_dir, user_id, conversation_id, id)?;
	if !filesystem::check_path_exists(&pending) {
		return Err(Error::NotFound("attachment not uploaded".to_string()));
	}

	let bytes = filesystem::read_file(&pending)?;
	let media_type = image_processing::sniff(&bytes)
		.ok_or_else(|| Error::Chat("attachment is not an image".to_string()))?;
	filesystem::rename(
		&pending,
		&attachment_path(data_dir, user_id, conversation_id, id, media_type)?,
	)?;

	Ok((StoredBytes::new(bytes.len() as u64), media_type))
}

/// `{data_dir}/{user}/workspaces/{conversation}/attachments/{id}.{ext}` —
/// inside the model's tool workspace, so attachments are reachable again
/// after compaction, and with an extension so the model can tell the type.
pub(crate) fn attachment_path(
	data_dir: &DataDir,
	user_id: UserId,
	conversation_id: ConversationId,
	id: AttachmentId,
	media_type: MediaType,
) -> Result<SafePath> {
	filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user_id}/workspaces/{conversation_id}/attachments/{id}.{}", media_type.ext()),
	)
}

/// The uploaded-but-not-yet-sent file: extension-less, since the media type
/// is only stamped on at send time (see [`finalize_pending`]).
fn pending_path(
	data_dir: &DataDir,
	user_id: UserId,
	conversation_id: ConversationId,
	id: AttachmentId,
) -> Result<SafePath> {
	filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user_id}/workspaces/{conversation_id}/attachments/{id}"),
	)
}
