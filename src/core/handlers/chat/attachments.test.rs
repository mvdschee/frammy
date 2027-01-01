use super::{
	INLINE_IMAGE_MAX_BYTES, INLINE_IMAGE_TOTAL_MAX_BYTES, InlineImageBudget,
	MAX_PENDING_ATTACHMENTS, decode_text_prefix, file_prompt, finalize_pending, load_attachment,
	read_stored_if_fits, sweep_pending, upload_attachment,
};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			chat::conversations::{create_conversation, delete_conversation},
			filesystem,
		},
		models::{
			auth::UserId,
			chat::conversations::{
				ChatMessageId, Container, ConversationId, CreateConversationPayload,
				MessageAttachment, ServeMediaType,
			},
			config::DataDir,
			filesystem::{SafePath, UploadFileName},
			providers::keys::ProviderId,
			settings::AllowedModel,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	utils::{TestDir, seed_openrouter_settings, seed_user, write_test_file},
};

fn open_store(name: &str) -> Result<(Database, DataDir, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	seed_openrouter_settings(&db)?;
	let data_dir = DataDir::try_new(&dir_str)?;
	Ok((db, data_dir, dir))
}

fn create_chat(
	db: &Database,
	user: UserId,
) -> Result<crate::core::models::chat::conversations::Conversation> {
	create_conversation(
		db,
		user,
		CreateConversationPayload {
			title: None,
			private: None,
			provider: ProviderId::try_new("openrouter")?,
			model: AllowedModel::try_new("openai/gpt-4o-mini")?,
			effort: None,
			artifact_id: None,
			container: Some(Container::Unfiled),
		},
	)
}

#[tokio::test]
async fn text_file_attachments_are_stored_named_and_inlined() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-text")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("notes.md")?;
	let text = b"# Title\n\nhello";
	let saved = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name.clone()),
		text.to_vec(),
	)
	.await?;
	assert_eq!(saved.media_type, ServeMediaType::Text);
	assert_eq!(saved.file_name.as_ref().map(|n| n.as_str()), Some("notes.md"));

	let (size, media_type, stored_name) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(&name),
	)?;
	assert_eq!(media_type, ServeMediaType::Text);
	assert_eq!(stored_name.as_str(), "notes.md");
	assert!(
		stored_path_for_test(&data_dir, user, conversation.id, "notes.md")?
			.as_str()
			.ends_with("/attachments/notes.md")
	);
	assert!(
		std::path::Path::new(
			stored_path_for_test(&data_dir, user, conversation.id, "notes.md")?.as_str()
		)
		.exists()
	);
	let attachment = MessageAttachment::try_new(
		ChatMessageId::new(),
		saved.id,
		user,
		conversation.id,
		Some(stored_name),
		size,
		media_type,
	)?;
	let prompt = file_prompt(&data_dir, &attachment)?;
	assert!(prompt.contains(&format!(
		"Attached file: /attachments/notes.md (text/plain, {} bytes)",
		text.len()
	)));
	assert!(prompt.contains("# Title\n\nhello"));
	Ok(())
}

#[tokio::test]
async fn binary_file_attachments_are_metadata_only() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-binary")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("report.pdf")?;
	let saved = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name.clone()),
		b"%PDF-1.4\n\x00binary".to_vec(),
	)
	.await?;
	assert_eq!(saved.media_type, ServeMediaType::Pdf);

	let (size, media_type, stored_name) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(&name),
	)?;
	assert_eq!(media_type, ServeMediaType::Pdf);
	let attachment = MessageAttachment::try_new(
		ChatMessageId::new(),
		saved.id,
		user,
		conversation.id,
		Some(stored_name),
		size,
		media_type,
	)?;
	let prompt = file_prompt(&data_dir, &attachment)?;
	assert!(prompt.contains("Attached file: /attachments/report.pdf (application/pdf"));
	assert!(prompt.contains("Binary file contents are not included."));
	Ok(())
}

#[tokio::test]
async fn image_attachments_still_use_the_image_pipeline() -> Result<()> {
	use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
	let png = BASE64
		.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==")
		.map_err(|e| Error::Config(e.to_string()))?;
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-image")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("pixel.png")?;
	let saved = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name),
		png,
	)
	.await?;
	assert_eq!(saved.media_type, ServeMediaType::Jpeg);
	// the stored size is the post-processing (re-encoded) size, which is what
	// the quota accounted for and what the file on disk holds
	let pending_path = pending_path_for_test(&data_dir, user, conversation.id, "pixel.png")?;
	let pending = std::fs::metadata(pending_path.as_str())?;
	assert_eq!(saved.size.value(), pending.len());
	assert_eq!(saved.file_name.as_ref().map(|name| name.as_str()), Some("pixel.png"));

	let (_, media_type, stored_name) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		saved.file_name.as_ref(),
	)?;
	assert_eq!(media_type, ServeMediaType::Jpeg);
	// the upload name and extension stay as uploaded under /attachments
	assert_eq!(stored_name.as_str(), "pixel.png");
	assert!(!std::path::Path::new(pending_path.as_str()).exists());
	let stored = stored_path_for_test(&data_dir, user, conversation.id, "pixel.png")?;
	assert!(std::path::Path::new(stored.as_str()).exists());
	Ok(())
}

#[tokio::test]
async fn upload_names_are_preserved_and_numbered_on_collision() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-numbering")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let limits = crate::core::models::config::StorageLimits::defaults();
	let name = UploadFileName::try_new("preview.html")?;

	// the upload name and extension are kept exactly, with no id prefix
	let first = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(name.clone()),
		b"<h1>one</h1>".to_vec(),
	)
	.await?;
	assert_eq!(first.file_name.as_ref().map(|n| n.as_str()), Some("preview.html"));
	let pending = pending_path_for_test(&data_dir, user, conversation.id, "preview.html")?;
	assert!(std::path::Path::new(pending.as_str()).exists());

	// a second upload of the same name is numbered before the extension
	let second = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(name.clone()),
		b"<h1>two</h1>".to_vec(),
	)
	.await?;
	assert_eq!(second.file_name.as_ref().map(|n| n.as_str()), Some("preview-2.html"));

	let (size1, media_type, name1) =
		finalize_pending(&data_dir, &limits, user, conversation.id, first.file_name.as_ref())?;
	let (size2, _, name2) =
		finalize_pending(&data_dir, &limits, user, conversation.id, second.file_name.as_ref())?;
	assert_eq!(name1.as_str(), "preview.html");
	assert_eq!(name2.as_str(), "preview-2.html");
	let stored1 = stored_path_for_test(&data_dir, user, conversation.id, "preview.html")?;
	let stored2 = stored_path_for_test(&data_dir, user, conversation.id, "preview-2.html")?;
	assert_eq!(std::fs::read(stored1.as_str())?, b"<h1>one</h1>");
	assert_eq!(std::fs::read(stored2.as_str())?, b"<h1>two</h1>");

	// a finalized file also counts as taken: the next upload numbers past both
	let third = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(name),
		b"<h1>three</h1>".to_vec(),
	)
	.await?;
	assert_eq!(third.file_name.as_ref().map(|n| n.as_str()), Some("preview-3.html"));

	// the stored name is what the model sees at send time
	let attachment = MessageAttachment::try_new(
		ChatMessageId::new(),
		second.id,
		user,
		conversation.id,
		Some(name2),
		size2,
		ServeMediaType::Text,
	)?;
	let prompt = file_prompt(&data_dir, &attachment)?;
	assert!(prompt.contains("Attached file: /attachments/preview-2.html"), "{prompt}");
	assert!(prompt.contains("<h1>two</h1>"), "{prompt}");
	let reference = super::attachment_reference(&attachment, "older");
	assert!(reference.starts_with("Attached file: /attachments/preview-2.html"), "{reference}");
	assert_eq!(size1.value(), 12);
	Ok(())
}

#[tokio::test]
async fn unnamed_image_uploads_get_an_attachment_name_and_numbering() -> Result<()> {
	use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
	let png = BASE64
		.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==")
		.map_err(|e| Error::Config(e.to_string()))?;
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-unnamed")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let limits = crate::core::models::config::StorageLimits::defaults();

	let first =
		upload_attachment(&db, &data_dir, &limits, user, conversation.id, None, png.clone())
			.await?;
	assert_eq!(first.file_name.as_ref().map(|n| n.as_str()), Some("attachment.jpg"));
	let second =
		upload_attachment(&db, &data_dir, &limits, user, conversation.id, None, png).await?;
	assert_eq!(second.file_name.as_ref().map(|n| n.as_str()), Some("attachment-2.jpg"));

	// sending without a name still finds the single unnamed pending upload
	let (_, _, name) = finalize_pending(&data_dir, &limits, user, conversation.id, None)?;
	assert_eq!(name.as_str(), "attachment.jpg");
	let stored = stored_path_for_test(&data_dir, user, conversation.id, "attachment.jpg")?;
	assert!(std::path::Path::new(stored.as_str()).exists());
	Ok(())
}

#[tokio::test]
async fn hidden_upload_names_are_rejected_and_long_names_trim_when_numbered() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-name-rules")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let limits = crate::core::models::config::StorageLimits::defaults();

	// a dot-leading name would collide with the hidden pending folder and the
	// file tools skip dot entries, so it is refused at upload
	for raw in [".pending", ".env"] {
		let rejected = upload_attachment(
			&db,
			&data_dir,
			&limits,
			user,
			conversation.id,
			Some(UploadFileName::try_new(raw)?),
			b"hidden".to_vec(),
		)
		.await;
		assert!(matches!(rejected, Err(Error::Upload(_))), "{raw}");
	}

	// a long name still numbers within the 255-character upload cap
	let long = format!("{}.css", "a".repeat(250));
	assert_eq!(long.chars().count(), 254);
	let first = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(UploadFileName::try_new(&long)?),
		b"body{}".to_vec(),
	)
	.await?;
	let second = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(UploadFileName::try_new(&long)?),
		b"body{}".to_vec(),
	)
	.await?;
	let trimmed = second.file_name.as_ref().map(|n| n.as_str().to_string()).expect("name");
	assert!(trimmed.chars().count() <= 255, "{trimmed}");
	assert!(trimmed.ends_with("-2.css"), "{trimmed}");
	assert_eq!(first.file_name.as_ref().map(|n| n.as_str()), Some(long.as_str()));
	Ok(())
}

#[tokio::test]
async fn file_uploads_need_a_name_and_heic_is_rejected() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-invalid")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;

	let no_name = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		None,
		b"hello".to_vec(),
	)
	.await;
	assert!(matches!(no_name, Err(Error::Upload(_))));

	let heic = b"\x00\x00\x00\x18ftypheic".to_vec();
	let rejected = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(UploadFileName::try_new("photo.heic")?),
		heic,
	)
	.await;
	assert!(matches!(rejected, Err(Error::Chat(_))));
	Ok(())
}

#[tokio::test]
async fn pending_uploads_are_swept_only_when_old_and_unsent() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-sweep")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("notes.md")?;
	let limits = crate::core::models::config::StorageLimits::defaults();

	let pending = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(name.clone()),
		b"draft".to_vec(),
	)
	.await?;
	assert_eq!(pending.file_name.as_ref().map(|n| n.as_str()), Some("notes.md"));
	// same name while it is still pending: numbered so both can be sent
	let sent = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(name),
		b"sent".to_vec(),
	)
	.await?;
	assert_eq!(sent.file_name.as_ref().map(|n| n.as_str()), Some("notes-2.md"));
	let (_, _, sent_name) =
		finalize_pending(&data_dir, &limits, user, conversation.id, sent.file_name.as_ref())?;
	assert_eq!(sent_name.as_str(), "notes-2.md");
	// a model-written file in the attachments folder must survive too
	let folder = filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{}/attachments", conversation.id),
	)?;
	write_test_file(folder.as_str(), "keep.txt", b"keep")?;

	let future = chrono::Utc::now() + chrono::Duration::minutes(1);
	assert_eq!(sweep_pending(&data_dir, &limits, user, conversation.id, future)?, 1);

	let pending_path = pending_path_for_test(&data_dir, user, conversation.id, "notes.md")?;
	assert!(!std::path::Path::new(pending_path.as_str()).exists());
	let sent_path = stored_path_for_test(&data_dir, user, conversation.id, "notes-2.md")?;
	assert!(std::path::Path::new(sent_path.as_str()).exists());
	assert!(std::path::Path::new(folder.as_str()).join("keep.txt").exists());

	// a fresh pending upload is untouched by an older cutoff, then swept by a
	// newer one
	let fresh = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(UploadFileName::try_new("notes.md")?),
		b"new".to_vec(),
	)
	.await?;
	assert_eq!(fresh.file_name.as_ref().map(|n| n.as_str()), Some("notes.md"));
	let past = chrono::Utc::now() - chrono::Duration::hours(1);
	assert_eq!(sweep_pending(&data_dir, &limits, user, conversation.id, past)?, 0);
	assert_eq!(sweep_pending(&data_dir, &limits, user, conversation.id, future)?, 1);
	let fresh_path = pending_path_for_test(&data_dir, user, conversation.id, "notes.md")?;
	assert!(!std::path::Path::new(fresh_path.as_str()).exists());
	Ok(())
}

#[test]
fn decode_text_prefix_rejects_binary_and_trims_split_characters() {
	assert_eq!(decode_text_prefix(b"hello"), Some("hello"));
	assert_eq!(decode_text_prefix(&[b'h', 0]), None);
	assert_eq!(decode_text_prefix(&[0xff, 0xfe]), None);
	let mut split = b"ok".to_vec();
	split.push(0xc3);
	assert_eq!(decode_text_prefix(&split), Some("ok"));
}

#[test]
fn inline_image_budget_enforces_per_image_and_aggregate_caps() {
	let mut budget = InlineImageBudget::new();
	assert_eq!(budget.allowance(), INLINE_IMAGE_MAX_BYTES);

	// one image over the per-image cap is refused without consuming budget
	assert!(!budget.try_reserve(crate::core::models::chat::conversations::StoredBytes::new(
		INLINE_IMAGE_MAX_BYTES + 1
	)));
	assert!(budget.try_reserve(crate::core::models::chat::conversations::StoredBytes::new(
		INLINE_IMAGE_MAX_BYTES
	)));
	assert!(budget.try_reserve(crate::core::models::chat::conversations::StoredBytes::new(
		INLINE_IMAGE_MAX_BYTES
	)));
	assert_eq!(budget.allowance(), 0);
	assert!(!budget.try_reserve(crate::core::models::chat::conversations::StoredBytes::new(1)));
	const {
		assert!(INLINE_IMAGE_TOTAL_MAX_BYTES >= INLINE_IMAGE_MAX_BYTES);
	}
}

#[tokio::test]
async fn pending_attachment_count_is_bounded() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-pending-cap")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("notes.md")?;

	let mut uploaded = Vec::new();
	for _ in 0..MAX_PENDING_ATTACHMENTS {
		let saved = upload_attachment(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			user,
			conversation.id,
			Some(name.clone()),
			b"note".to_vec(),
		)
		.await?;
		uploaded.push(saved);
	}
	let over = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name.clone()),
		b"note".to_vec(),
	)
	.await;
	assert!(matches!(over, Err(Error::Upload(_))));

	// finalizing one frees a pending slot
	finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		uploaded[0].file_name.as_ref(),
	)?;
	upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name),
		b"note".to_vec(),
	)
	.await?;
	Ok(())
}

#[tokio::test]
async fn sweep_pending_continues_past_the_first_page() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-sweep-pages")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let limits = crate::core::models::config::StorageLimits::defaults();

	// 1100 old pending files: an early-stopping 1000-entry sweep would leave
	// the rest behind.
	let folder = filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{}/attachments/.pending", conversation.id),
	)?;
	std::fs::create_dir_all(folder.as_str())?;
	for i in 0..1100 {
		std::fs::write(format!("{}/old-{i:04}.txt", folder.as_str()), b"old")?;
	}

	let future = chrono::Utc::now() + chrono::Duration::minutes(1);
	assert_eq!(sweep_pending(&data_dir, &limits, user, conversation.id, future)?, 1100);
	assert!(!std::path::Path::new(folder.as_str()).exists());
	Ok(())
}

#[tokio::test]
async fn stored_reads_are_bounded_by_metadata_and_finalize_reads_only_a_prefix() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-bounded")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("photo.png")?;
	let limits = crate::core::models::config::StorageLimits::defaults();

	let saved = upload_attachment(
		&db,
		&data_dir,
		&limits,
		user,
		conversation.id,
		Some(name.clone()),
		vec![0u8; 4],
	)
	.await?;
	let pending_path = pending_path_for_test(&data_dir, user, conversation.id, "photo.png")?;
	let file = std::fs::File::create(pending_path.as_str())?;
	file.set_len(filesystem::MAX_UPLOAD_BYTES as u64 + 1)?;

	// finalization rejects the oversized sparse pending file from metadata,
	// without reading it in full
	let rejected =
		finalize_pending(&data_dir, &limits, user, conversation.id, saved.file_name.as_ref());
	assert!(matches!(rejected, Err(Error::Upload(_))));
	assert!(std::path::Path::new(pending_path.as_str()).exists());

	// the bounded stored read also refuses from metadata alone
	let stored = stored_path_for_test(&data_dir, user, conversation.id, "photo.png")?;
	let stored_file = std::fs::File::create(stored.as_str())?;
	stored_file.set_len(filesystem::MAX_UPLOAD_BYTES as u64 + 1)?;
	let attachment = MessageAttachment::try_new(
		ChatMessageId::new(),
		saved.id,
		user,
		conversation.id,
		Some(name),
		size_from_u64(filesystem::MAX_UPLOAD_BYTES as u64 + 1),
		ServeMediaType::Png,
	)?;
	assert!(read_stored_if_fits(&data_dir, &attachment, INLINE_IMAGE_MAX_BYTES)?.is_none());
	Ok(())
}

fn size_from_u64(value: u64) -> crate::core::models::chat::conversations::StoredBytes {
	crate::core::models::chat::conversations::StoredBytes::new(value)
}

fn pending_path_for_test(
	data_dir: &DataDir,
	user: UserId,
	conversation: ConversationId,
	file_name: &str,
) -> Result<SafePath> {
	filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{conversation}/attachments/.pending/{file_name}"),
	)
}

fn stored_path_for_test(
	data_dir: &DataDir,
	user: UserId,
	conversation: ConversationId,
	file_name: &str,
) -> Result<SafePath> {
	filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{conversation}/attachments/{file_name}"),
	)
}

#[tokio::test]
async fn attachment_reads_go_through_the_owned_live_conversation() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-owner")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, owner)?;
	let name = UploadFileName::try_new("notes.md")?;
	let saved = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		conversation.id,
		Some(name.clone()),
		b"hello".to_vec(),
	)
	.await?;
	let (size, media_type, stored_name) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		conversation.id,
		saved.file_name.as_ref(),
	)?;
	assert_eq!(stored_name.as_str(), "notes.md");

	let message_id = ChatMessageId::new();
	let now = chrono::Utc::now().to_rfc3339();
	db.execute(
		schemas::MESSAGES_INSERT,
		vec![
			DbValue::Text(message_id.to_string()),
			DbValue::Text(conversation.id.to_string()),
			DbValue::Text("user".to_string()),
			DbValue::Text("hello".to_string()),
			DbValue::Text(String::new()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(now.clone()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(owner.to_string()),
		],
	)?;
	db.execute(
		schemas::ATTACHMENTS_INSERT,
		vec![
			DbValue::Text(message_id.to_string()),
			DbValue::Text(saved.id.to_string()),
			DbValue::Text(owner.to_string()),
			DbValue::Text(conversation.id.to_string()),
			DbValue::Integer(size.value() as i64),
			DbValue::Text(now),
			DbValue::Text(media_type.as_str().to_string()),
			DbValue::Text("notes.md".to_string()),
		],
	)?;

	let content = load_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		saved.id,
	)?;
	assert_eq!(content.bytes, b"hello");

	// Another account never reads the row, and a soft-deleted conversation
	// hides its attachments from the owner too.
	assert!(matches!(
		load_attachment(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			other,
			saved.id
		),
		Err(Error::NotFound(_))
	));
	delete_conversation(&db, owner, conversation.id)?;
	assert!(matches!(
		load_attachment(
			&db,
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			owner,
			saved.id
		),
		Err(Error::NotFound(_))
	));
	Ok(())
}
