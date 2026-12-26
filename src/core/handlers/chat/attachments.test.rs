use super::{decode_text_prefix, file_prompt, finalize_pending, upload_attachment};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::chat::conversations::create_conversation,
		models::{
			auth::UserId,
			chat::conversations::{
				ChatMessageId, Container, CreateConversationPayload, MessageAttachment,
				ServeMediaType,
			},
			config::DataDir,
			filesystem::{SafePath, UploadFileName},
			providers::keys::ProviderId,
			settings::AllowedModel,
		},
	},
	repository::db::Database,
	utils::TestDir,
};

fn open_store(name: &str) -> Result<(Database, DataDir, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	let data_dir = DataDir::from(SafePath::new(&dir_str)?);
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
	let user = UserId::new();
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("notes.md")?;
	let text = b"# Title\n\nhello";
	let saved =
		upload_attachment(&db, &data_dir, user, conversation.id, Some(name.clone()), text.to_vec())
			.await?;
	assert_eq!(saved.media_type, ServeMediaType::Text);
	assert_eq!(saved.file_name.as_ref().map(|n| n.as_str()), Some("notes.md"));

	let (size, media_type) =
		finalize_pending(&data_dir, user, conversation.id, saved.id, Some(&name))?;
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
	let user = UserId::new();
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("report.pdf")?;
	let saved = upload_attachment(
		&db,
		&data_dir,
		user,
		conversation.id,
		Some(name.clone()),
		b"%PDF-1.4\n\x00binary".to_vec(),
	)
	.await?;
	assert_eq!(saved.media_type, ServeMediaType::Pdf);

	let (size, media_type) =
		finalize_pending(&data_dir, user, conversation.id, saved.id, Some(&name))?;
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
	let user = UserId::new();
	let conversation = create_chat(&db, user)?;
	let name = UploadFileName::try_new("pixel.png")?;
	let saved = upload_attachment(&db, &data_dir, user, conversation.id, Some(name), png).await?;
	assert_eq!(saved.media_type, ServeMediaType::Jpeg);

	let (_, media_type) =
		finalize_pending(&data_dir, user, conversation.id, saved.id, saved.file_name.as_ref())?;
	assert_eq!(media_type, ServeMediaType::Jpeg);
	Ok(())
}

#[tokio::test]
async fn file_uploads_need_a_name_and_heic_is_rejected() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-attachments-test-invalid")?;
	let user = UserId::new();
	let conversation = create_chat(&db, user)?;

	let no_name =
		upload_attachment(&db, &data_dir, user, conversation.id, None, b"hello".to_vec()).await;
	assert!(matches!(no_name, Err(Error::Upload(_))));

	let heic = b"\x00\x00\x00\x18ftypheic".to_vec();
	let rejected = upload_attachment(
		&db,
		&data_dir,
		user,
		conversation.id,
		Some(UploadFileName::try_new("photo.heic")?),
		heic,
	)
	.await;
	assert!(matches!(rejected, Err(Error::Chat(_))));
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
