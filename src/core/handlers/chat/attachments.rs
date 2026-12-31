//! Attachments: upload, serve, and delete user-uploaded files.

use crate::{
	Error, Result,
	core::{
		handlers::{
			chat::conversations,
			filesystem::{self, ConfinedDir, EntryKind},
			storage::{StorageGuard, UserStorage},
		},
		models::{
			auth::UserId,
			chat::conversations::{
				AttachmentId, ConversationId, MessageAttachment, ServeMediaType, StoredBytes,
			},
			config::{DataDir, StorageLimits},
			filesystem::{RelativePath, UploadFileName},
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::{image_processing, limits::AsyncGate},
};
use chrono::{DateTime, Utc};
use std::sync::OnceLock;
use tokio::task::spawn_blocking;

/// Most bytes of a text attachment inlined into the model message. Files
/// larger than this are truncated; binary files are never inlined.
pub const ATTACHMENT_TEXT_MAX_BYTES: usize = 64 * 1024;

pub use crate::core::models::chat::conversations::{
	INLINE_IMAGE_MAX_BYTES, INLINE_IMAGE_TOTAL_MAX_BYTES,
};

/// Most pending-attachment files one conversation may hold at once.
pub const MAX_PENDING_ATTACHMENTS: usize = 64;

/// Concurrent image decodes allowed across the process.
const MAX_CONCURRENT_IMAGE_DECODES: usize = 2;
static IMAGE_DECODE_GATE: OnceLock<AsyncGate> = OnceLock::new();

fn image_decode_gate() -> &'static AsyncGate {
	IMAGE_DECODE_GATE.get_or_init(|| AsyncGate::new(MAX_CONCURRENT_IMAGE_DECODES))
}
/// One paginated cleanup pass inspects this many directory entries at a time.
const PENDING_SWEEP_PAGE: usize = 1000;
/// Bytes read from a pending upload to sniff its media type at send time.
const SNIFF_PREFIX_BYTES: usize = 4096;

/// Tracks the aggregate inline-image byte budget for one message or live tool
/// run. Construction is the validation; reserve succeeds only while the
/// per-image and remaining aggregate budgets both allow the bytes.
pub struct InlineImageBudget {
	remaining: u64,
}

impl InlineImageBudget {
	pub fn new() -> Self {
		Self {
			remaining: INLINE_IMAGE_TOTAL_MAX_BYTES,
		}
	}

	pub fn try_reserve(&mut self, bytes: StoredBytes) -> bool {
		let len = bytes.value();
		if len > INLINE_IMAGE_MAX_BYTES || len > self.remaining {
			return false;
		}
		self.remaining -= len;
		true
	}

	/// The largest image the next reservation can take right now: the
	/// smaller of the per-image cap and the remaining aggregate budget.
	pub fn allowance(&self) -> u64 {
		self.remaining.min(INLINE_IMAGE_MAX_BYTES)
	}
}

impl Default for InlineImageBudget {
	fn default() -> Self {
		Self::new()
	}
}

/// One uploaded attachment, stored on disk in the conversation's workspace.
pub struct SavedAttachment {
	pub id: AttachmentId,
	/// Stored (post-compression for images) byte count.
	pub size: StoredBytes,
	pub file_name: Option<UploadFileName>,
	pub media_type: ServeMediaType,
}

/// The bytes of a stored attachment plus the media type and name to serve it
/// under.
pub struct AttachmentContent {
	pub bytes: Vec<u8>,
	pub media_type: ServeMediaType,
	pub file_name: Option<UploadFileName>,
}

/// Stores one uploaded file in the conversation's workspace. Images go
/// through the existing preprocessing pipeline (decode, EXIF orientation,
/// downscale, JPEG); anything else is stored unchanged under the media type
/// its bytes and file name imply. A file attachment needs its upload name;
/// an image can fall back to an id-based name.
pub async fn upload_attachment(
	db: &Database,
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	conversation_id: ConversationId,
	file_name: Option<UploadFileName>,
	raw: Vec<u8>,
) -> Result<SavedAttachment> {
	filesystem::check_upload_size(&raw, limits.max_upload_bytes)?;

	conversations::load_owned_conversation(db, user_id, conversation_id)?;

	let sniffed = image_processing::sniff(&raw);
	let (bytes, media_type) = if sniffed.is_some() {
		// CPU-bound decode/encode: keep it off the async runtime's workers,
		// gated so concurrent uploads cannot exhaust memory or CPU.
		let permit = image_decode_gate().acquire().await?;
		let processed = spawn_blocking(move || {
			let _permit = permit;
			image_processing::process_image(&raw)
		})
		.await
		.map_err(|e| Error::Image(format!("attachment preprocessing: {e}")))?
		.ok_or_else(|| Error::Chat("unsupported image format".to_string()))?;
		(processed.bytes, ServeMediaType::from(processed.media_type))
	} else {
		// HEIC (iPhone photos) gets its own named rejection: the image crate
		// cannot decode it, so the user is told what to do instead of guessing.
		if image_processing::is_heic(&raw) {
			return Err(Error::Chat(
				"HEIC images (iPhone photos) are not supported: convert to JPG or PNG".to_string(),
			));
		}
		let name = file_name.as_ref().ok_or_else(|| {
			Error::Upload("file name is required for file attachments".to_string())
		})?;
		let media_type = filesystem::sniff_media_type(&raw, name.as_str());
		(raw, media_type)
	};
	// The stored bytes are what count against the upload and storage caps:
	// image preprocessing can shrink or re-encode the original upload.
	filesystem::check_upload_size(&bytes, limits.max_upload_bytes)?;

	let id = AttachmentId::new();
	let path = pending_relative(conversation_id, id)?;
	let storage = UserStorage::for_user(data_dir, user_id, limits)?;
	storage.with_lock(|guard| {
		if pending_count(guard, conversation_id)? >= MAX_PENDING_ATTACHMENTS {
			return Err(Error::Upload(format!(
				"at most {MAX_PENDING_ATTACHMENTS} pending attachments per conversation"
			)));
		}
		guard.write_file(&path, &bytes)?;
		Ok(())
	})?;

	Ok(SavedAttachment {
		id,
		size: StoredBytes::new(bytes.len() as u64),
		file_name,
		media_type,
	})
}

/// Counts extension-less pending upload files in one conversation's
/// attachments directory.
fn pending_count(guard: &StorageGuard, conversation_id: ConversationId) -> Result<usize> {
	let dir_rel = attachments_dir_relative(conversation_id)?;
	if !guard.dir().exists(&dir_rel)? {
		return Ok(0);
	}
	let attachments = guard.dir().open_dir(&dir_rel)?;
	let mut count = 0usize;
	for entry in attachments.entries()? {
		let name = entry.name.as_str();
		if entry.kind == EntryKind::File && !name.contains('.') && AttachmentId::parse(name).is_ok()
		{
			count += 1;
		}
	}
	Ok(count)
}

fn user_root_dir(data_dir: &DataDir, user_id: UserId) -> Result<ConfinedDir> {
	let root = filesystem::user_root(data_dir, user_id)?;
	ConfinedDir::open_trusted(&root)
}

/// Loads a stored attachment for its owner through the owned, live
/// conversation; another user's id, a soft-deleted conversation, or an
/// unknown id reads as not found (no existence leak). Only sent messages have
/// rows, so pending uploads never serve.
pub fn load_attachment(
	db: &Database,
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	id: AttachmentId,
) -> Result<AttachmentContent> {
	let row: Option<MessageAttachment> = db.get_record(
		schemas::ATTACHMENTS_FIND_BY_ID,
		vec![DbValue::Text(id.to_string()), DbValue::Text(user_id.to_string())],
	)?;

	match row {
		Some(row) if row.user_id == user_id => read_stored(data_dir, limits, &row),
		_ => Err(Error::NotFound("attachment not found".to_string())),
	}
}

/// Reads a stored attachment's bytes plus its media type and file name
/// straight off disk, without the serve-route ownership check (used at send
/// time, where the attachment rows were already loaded).
pub fn read_stored(
	data_dir: &DataDir,
	limits: &StorageLimits,
	attachment: &MessageAttachment,
) -> Result<AttachmentContent> {
	let data_root = user_root_dir(data_dir, attachment.user_id)?;
	let path =
		attachment_relative(attachment.conversation_id, attachment.id, attachment.media_type)?;
	let bytes = data_root.read_bounded(&path, limits.max_upload_bytes as u64)?;

	Ok(AttachmentContent {
		bytes,
		media_type: attachment.media_type,
		file_name: attachment.file_name.clone(),
	})
}

/// Reads a stored attachment only when its opened-handle metadata and a
/// post-open growth check both fit `max_bytes`; `None` means the file is
/// larger and its bytes are not read. Used for budgeted inline images.
pub fn read_stored_if_fits(
	data_dir: &DataDir,
	attachment: &MessageAttachment,
	max_bytes: u64,
) -> Result<Option<AttachmentContent>> {
	let data_root = user_root_dir(data_dir, attachment.user_id)?;
	let path =
		attachment_relative(attachment.conversation_id, attachment.id, attachment.media_type)?;
	let Some(bytes) = data_root.read_bounded_if_fits(&path, max_bytes)? else {
		return Ok(None);
	};
	Ok(Some(AttachmentContent {
		bytes,
		media_type: attachment.media_type,
		file_name: attachment.file_name.clone(),
	}))
}

/// Send-time step between upload and the message's attachment row: confirms
/// the pending file exists, decides its media type (image sniffing first,
/// then the upload name) from a bounded prefix, and renames it to its final
/// `{id}.{ext}` name. Returns the stored byte count and media type for the row.
pub(crate) fn finalize_pending(
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	conversation_id: ConversationId,
	id: AttachmentId,
	file_name: Option<&UploadFileName>,
) -> Result<(StoredBytes, ServeMediaType)> {
	let storage = UserStorage::for_user(data_dir, user_id, limits)?;
	storage.with_lock(|guard| finalize_pending_in(guard, limits, conversation_id, id, file_name))
}

/// [`finalize_pending`] inside a caller-held account storage lock.
pub(crate) fn finalize_pending_in(
	guard: &mut StorageGuard,
	limits: &StorageLimits,
	conversation_id: ConversationId,
	id: AttachmentId,
	file_name: Option<&UploadFileName>,
) -> Result<(StoredBytes, ServeMediaType)> {
	let pending = pending_relative(conversation_id, id)?;
	if !guard.dir().exists(&pending)? {
		return Err(Error::NotFound("attachment not uploaded".to_string()));
	}

	let (metadata, prefix) = guard.dir().metadata_and_prefix(&pending, SNIFF_PREFIX_BYTES)?;
	let size = metadata.len();
	if size > limits.max_upload_bytes as u64 {
		return Err(Error::Upload(format!(
			"file exceeds the {}-byte limit",
			limits.max_upload_bytes
		)));
	}
	let media_type = if let Some(image) = image_processing::sniff(&prefix) {
		ServeMediaType::from(image)
	} else {
		let name = file_name.ok_or_else(|| {
			Error::Upload("file name is required for file attachments".to_string())
		})?;
		filesystem::sniff_media_type(&prefix, name.as_str())
	};
	let finalized = attachment_relative(conversation_id, id, media_type)?;
	guard.move_file(&pending, &finalized)?;

	Ok((StoredBytes::new(size), media_type))
}

/// A bounded metadata/text reference for one attachment, used instead of
/// reading bytes for older history entries or over-budget images.
pub fn attachment_reference(attachment: &MessageAttachment, reason: &str) -> String {
	let name = attachment
		.file_name
		.as_ref()
		.map(|name| name.as_str().to_string())
		.unwrap_or_else(|| format!("attachment.{}", attachment.media_type.ext()));
	let kind = if attachment.media_type.image_type().is_some() {
		"image"
	} else {
		"file"
	};
	format!(
		"Attached {kind}: {name} ({}, {} bytes); {reason}",
		attachment.media_type.as_str(),
		attachment.size.value()
	)
}

/// Prompt text for a non-image attachment: text-like files (valid UTF-8,
/// bounded) are inlined; binary files carry name/type/size metadata only.
pub fn file_prompt(data_dir: &DataDir, attachment: &MessageAttachment) -> Result<String> {
	let name = attachment
		.file_name
		.as_ref()
		.map(|name| name.as_str().to_string())
		.unwrap_or_else(|| format!("attachment.{}", attachment.media_type.ext()));
	let header = format!(
		"Attached file: {name} ({}, {} bytes)",
		attachment.media_type.as_str(),
		attachment.size.value()
	);

	let text_like = matches!(
		attachment.media_type,
		ServeMediaType::Text | ServeMediaType::Svg | ServeMediaType::OctetStream
	);
	if !text_like {
		return Ok(format!("{header}. Binary file contents are not included."));
	}

	let data_root = user_root_dir(data_dir, attachment.user_id)?;
	let path =
		attachment_relative(attachment.conversation_id, attachment.id, attachment.media_type)?;
	let bytes = data_root.read_prefix(&path, ATTACHMENT_TEXT_MAX_BYTES + 4)?;
	let Some(text) = decode_text_prefix(&bytes) else {
		return Ok(format!("{header}. Binary file contents are not included."));
	};
	let truncated = attachment.size.value() > text.len() as u64;
	let text = truncate_at_char_boundary(text, ATTACHMENT_TEXT_MAX_BYTES);
	if text.is_empty() {
		return Ok(format!("{header}\n\n(empty file)"));
	}
	if truncated {
		Ok(format!("{header} (first {ATTACHMENT_TEXT_MAX_BYTES} bytes)\n\n{text}\n\n[truncated]"))
	} else {
		Ok(format!("{header}\n\n{text}"))
	}
}

/// Decodes the longest valid UTF-8 prefix; `None` when the bytes are binary
/// (an invalid sequence or a NUL byte).
fn decode_text_prefix(bytes: &[u8]) -> Option<&str> {
	let text = match std::str::from_utf8(bytes) {
		Ok(text) => text,
		// An incomplete sequence at the end means the read window split a
		// character; the prefix before it is still valid text.
		Err(e) if e.error_len().is_none() => std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?,
		Err(_) => return None,
	};
	if text.contains('\0') {
		return None;
	}
	Some(text)
}

fn truncate_at_char_boundary(text: &str, max_bytes: usize) -> &str {
	if text.len() <= max_bytes {
		return text;
	}
	let mut end = max_bytes;
	while end > 0 && !text.is_char_boundary(end) {
		end -= 1;
	}
	&text[..end]
}

/// `workspaces/{conversation}/attachments/{id}.{ext}` — relative to the
/// account's storage root, inside the model's tool workspace and with an
/// extension so the model can tell the type.
pub(crate) fn attachment_relative(
	conversation_id: ConversationId,
	id: AttachmentId,
	media_type: ServeMediaType,
) -> Result<RelativePath> {
	RelativePath::try_new(&format!(
		"workspaces/{conversation_id}/attachments/{id}.{}",
		media_type.ext()
	))
}

/// The uploaded-but-not-yet-sent file: extension-less, since the media type
/// is only stamped on at send time (see [`finalize_pending`]).
pub(crate) fn pending_relative(
	conversation_id: ConversationId,
	id: AttachmentId,
) -> Result<RelativePath> {
	RelativePath::try_new(&format!("workspaces/{conversation_id}/attachments/{id}"))
}

/// The attachments folder inside a conversation's workspace, relative to the
/// account's storage root.
fn attachments_dir_relative(conversation_id: ConversationId) -> Result<RelativePath> {
	RelativePath::try_new(&format!("workspaces/{conversation_id}/attachments"))
}

/// Removes uploads that were stored but never sent, once they are older than
/// `cutoff`. Pending files are stored extension-less under their attachment
/// id, while a finalized file always carries its media-type extension, so only
/// bare attachment-id names are candidates. The directory is processed in
/// pages so cleanup continues past the first page of kept entries. Returns how
/// many files were removed.
pub fn sweep_pending(
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	conversation_id: ConversationId,
	cutoff: DateTime<Utc>,
) -> Result<usize> {
	let storage = UserStorage::for_user(data_dir, user_id, limits)?;
	storage.with_lock(|guard| {
		let attachments_rel = attachments_dir_relative(conversation_id)?;
		if !guard.dir().exists(&attachments_rel)? {
			return Ok(0);
		}
		let attachments = guard.dir().open_dir(&attachments_rel)?;
		let entries = attachments.entries()?;
		let mut removed = 0usize;
		for page in entries.chunks(PENDING_SWEEP_PAGE) {
			for entry in page {
				if entry.kind != EntryKind::File {
					continue;
				}
				let name = entry.name.as_str();
				if name.contains('.') || AttachmentId::parse(name).is_err() {
					continue;
				}
				if attachments.modified(&entry.name)? >= cutoff {
					continue;
				}
				let full = attachments_rel.join(&entry.name)?;
				guard.delete_file(&full)?;
				removed += 1;
			}
		}
		Ok(removed)
	})
}

#[cfg(test)]
#[path = "attachments.test.rs"]
mod tests;
