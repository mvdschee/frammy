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

	let (size, media_type) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		saved.id,
		Some(&name),
	)?;
	assert_eq!(media_type, ServeMediaType::Text);
	let attachment = MessageAttachment::try_new(
		ChatMessageId::new(),
		saved.id,
		user,
		conversation.id,
		Some(name),
		size,
		media_type,
	)?;
	let prompt = file_prompt(&data_dir, &attachment)?;
	assert!(
		prompt.contains(&format!("Attached file: notes.md (text/plain, {} bytes)", text.len()))
	);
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

	let (size, media_type) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		saved.id,
		Some(&name),
	)?;
	assert_eq!(media_type, ServeMediaType::Pdf);
	let attachment = MessageAttachment::try_new(
		ChatMessageId::new(),
		saved.id,
		user,
		conversation.id,
		Some(name),
		size,
		media_type,
	)?;
	let prompt = file_prompt(&data_dir, &attachment)?;
	assert!(prompt.contains("Attached file: report.pdf (application/pdf"));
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
	let pending_path = attachment_path_for_test(&data_dir, user, conversation.id, saved.id)?;
	let pending = std::fs::metadata(pending_path.as_str())?;
	assert_eq!(saved.size.value(), pending.len());

	let (_, media_type) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		saved.id,
		saved.file_name.as_ref(),
	)?;
	assert_eq!(media_type, ServeMediaType::Jpeg);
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

	let pending = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name.clone()),
		b"draft".to_vec(),
	)
	.await?;
	// a sent attachment is finalized with an extension and must survive
	let sent = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name.clone()),
		b"sent".to_vec(),
	)
	.await?;
	finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		sent.id,
		Some(&name),
	)?;
	// a model-written file that is not an attachment id must survive too
	let folder = filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{}/attachments", conversation.id),
	)?;
	write_test_file(folder.as_str(), "keep.txt", b"keep")?;

	let future = chrono::Utc::now() + chrono::Duration::minutes(1);
	assert_eq!(
		sweep_pending(
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			user,
			conversation.id,
			future
		)?,
		1
	);

	let pending_path = filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{}/attachments/{}", conversation.id, pending.id),
	)?;
	assert!(!std::path::Path::new(pending_path.as_str()).exists());
	let sent_path = filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{}/attachments/{}.txt", conversation.id, sent.id),
	)?;
	assert!(std::path::Path::new(sent_path.as_str()).exists());
	assert!(std::path::Path::new(folder.as_str()).join("keep.txt").exists());

	// a fresh pending upload is untouched by an older cutoff, then swept by a
	// newer one
	let fresh = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name),
		b"new".to_vec(),
	)
	.await?;
	let past = chrono::Utc::now() - chrono::Duration::hours(1);
	assert_eq!(
		sweep_pending(
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			user,
			conversation.id,
			past
		)?,
		0
	);
	assert_eq!(
		sweep_pending(
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			user,
			conversation.id,
			future
		)?,
		1
	);
	let fresh_path = filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{}/attachments/{}", conversation.id, fresh.id),
	)?;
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
		uploaded[0].id,
		Some(&name),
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
	let name = UploadFileName::try_new("notes.md")?;

	// 1100 kept entries sort before the pending upload's UUID name; an
	// early-stopping 1000-entry sweep would never reach the pending file.
	let folder = filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{}/attachments", conversation.id),
	)?;
	std::fs::create_dir_all(folder.as_str())?;
	for i in 0..1100 {
		std::fs::write(format!("{}/!keep-{i:04}.txt", folder.as_str()), b"keep")?;
	}
	let pending = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name),
		b"old".to_vec(),
	)
	.await?;

	let future = chrono::Utc::now() + chrono::Duration::minutes(1);
	assert_eq!(
		sweep_pending(
			&data_dir,
			&crate::core::models::config::StorageLimits::defaults(),
			user,
			conversation.id,
			future
		)?,
		1
	);
	let pending_path = attachment_path_for_test(&data_dir, user, conversation.id, pending.id)?;
	assert!(!std::path::Path::new(pending_path.as_str()).exists());
	Ok(())
}

#[tokio::test]
async fn stored_reads_are_bounded_by_metadata_and_finalize_reads_only_a_prefix() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-bounded")?;
	let user = seed_user(&db, UserId::new());
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("photo.png")?;

	let saved = upload_attachment(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		Some(name),
		vec![0u8; 4],
	)
	.await?;
	let folder = filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{}/attachments", conversation.id),
	)?;
	std::fs::create_dir_all(folder.as_str())?;
	let pending_path = format!("{}/{}", folder.as_str(), saved.id);
	let file = std::fs::File::create(&pending_path)?;
	file.set_len(filesystem::MAX_UPLOAD_BYTES as u64 + 1)?;

	// finalization rejects the oversized sparse pending file from metadata,
	// without reading it in full
	let rejected = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		conversation.id,
		saved.id,
		None,
	);
	assert!(matches!(rejected, Err(Error::Upload(_))));
	assert!(std::path::Path::new(&pending_path).exists());

	// the bounded stored read also refuses from metadata alone
	let stored_path = format!("{}/{}.png", folder.as_str(), saved.id);
	let stored_file = std::fs::File::create(&stored_path)?;
	stored_file.set_len(filesystem::MAX_UPLOAD_BYTES as u64 + 1)?;
	let attachment = MessageAttachment::try_new(
		ChatMessageId::new(),
		saved.id,
		user,
		conversation.id,
		None,
		size_from_u64(filesystem::MAX_UPLOAD_BYTES as u64 + 1),
		ServeMediaType::Png,
	)?;
	assert!(read_stored_if_fits(&data_dir, &attachment, INLINE_IMAGE_MAX_BYTES)?.is_none());
	Ok(())
}

fn size_from_u64(value: u64) -> crate::core::models::chat::conversations::StoredBytes {
	crate::core::models::chat::conversations::StoredBytes::new(value)
}

fn attachment_path_for_test(
	data_dir: &DataDir,
	user: UserId,
	conversation: ConversationId,
	id: crate::core::models::chat::conversations::AttachmentId,
) -> Result<SafePath> {
	filesystem::safe_path(
		data_dir.as_str(),
		&format!("{user}/workspaces/{conversation}/attachments/{id}"),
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
	let (size, media_type) = finalize_pending(
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		conversation.id,
		saved.id,
		Some(&name),
	)?;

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
