use super::{
	PREVIEW_TOKEN_AUDIENCE, add_artifact_link, artifact_dir, create_artifact, delete_artifact,
	get_artifact, list_artifact_links, list_artifacts, list_trashed_artifacts, load_preview_file,
	mint_preview_token, remove_artifact_link, restore_artifacts_bulk, update_artifact,
	verify_preview_session, verify_preview_token,
};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{chat::conversations::delete_conversation, filesystem as fs_handlers},
		models::{
			artifact::artifacts::{
				ArtifactId, ArtifactKind, ArtifactTitle, BulkArtifactPayload,
				CreateArtifactPayload, MAX_BULK_ARTIFACTS, PreviewClaims, PreviewMediaType,
				PreviewToken, UpdateArtifactPayload,
			},
			auth::{JwtSecret, SessionVersion, UnixSeconds, UserId},
			chat::conversations::{Conversation, ConversationId},
			config::DataDir,
			filesystem::SafePath,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	utils::{TestDir, seed_user, write_test_file},
};

fn open_store(name: &str) -> Result<(Database, DataDir, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	let data_dir = DataDir::try_new(&dir_str)?;
	Ok((db, data_dir, dir))
}

fn create_payload(title: &str) -> Result<CreateArtifactPayload> {
	Ok(CreateArtifactPayload {
		title: ArtifactTitle::try_new(title)?,
		kind: ArtifactKind::Design,
	})
}

fn update_payload(title: &str) -> Result<UpdateArtifactPayload> {
	Ok(UpdateArtifactPayload {
		title: ArtifactTitle::try_new(title)?,
	})
}

/// Seeds one live conversation row, optionally linked to an artifact, with a
/// chosen `updated_at` so the "latest linked chat" ordering is deterministic.
fn seed_conversation(
	db: &Database,
	user: UserId,
	artifact_id: Option<ArtifactId>,
	updated_at: &str,
) -> Result<ConversationId> {
	let id = ConversationId::new();
	db.execute(
		schemas::CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text(String::new()),
			DbValue::Text("openrouter".to_string()),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::from_option_text(artifact_id.map(|id| id.to_string())),
			DbValue::Null,
			DbValue::Null,
			DbValue::Integer(0),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text(updated_at.to_string()),
		],
	)?;
	Ok(id)
}

fn load_conversation(db: &Database, user: UserId, id: ConversationId) -> Result<Conversation> {
	db.get_record::<Conversation>(
		schemas::CONVERSATIONS_FIND_BY_ID,
		vec![DbValue::Text(id.to_string()), DbValue::Text(user.to_string())],
	)?
	.ok_or_else(|| Error::NotFound("conversation not found".to_string()))
}

#[test]
fn create_list_get_patch_delete_round_trips() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-crud")?;
	let user = seed_user(&db, UserId::new());

	let created = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("  Landing page  ")?,
	)?;
	assert_eq!(created.title.to_string(), "Landing page");
	assert_eq!(created.kind, ArtifactKind::Design);
	assert_eq!(created.user_id, user);

	let folder = artifact_dir(&data_dir, user, created.id)?;
	assert!(std::path::Path::new(folder.as_ref().as_str()).exists());

	let listed = list_artifacts(&db, user)?;
	assert_eq!(listed.len(), 1);
	assert_eq!(listed[0].artifact.id, created.id);
	assert_eq!(listed[0].latest_conversation_id, None);

	assert_eq!(get_artifact(&db, user, created.id)?.title.to_string(), "Landing page");

	let updated = update_artifact(&db, user, created.id, update_payload("Portfolio")?)?;
	assert_eq!(updated.title.to_string(), "Portfolio");
	assert_eq!(get_artifact(&db, user, created.id)?.title.to_string(), "Portfolio");

	delete_artifact(&db, user, created.id)?;
	assert!(matches!(get_artifact(&db, user, created.id), Err(Error::NotFound(_))));
	assert!(list_artifacts(&db, user)?.is_empty());
	// soft delete: the row stays with deleted_at set, the folder stays on disk
	let deleted_rows = db.count(
		"SELECT count(*) FROM artifacts WHERE id = ?1 AND deleted_at IS NOT NULL",
		&[DbValue::Text(created.id.to_string())],
	)?;
	assert_eq!(deleted_rows, 1);
	assert!(std::path::Path::new(folder.as_ref().as_str()).exists());
	Ok(())
}

#[test]
fn list_includes_the_latest_linked_live_conversation() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-latest-chat")?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Design")?,
	)?;

	let older = seed_conversation(&db, user, Some(artifact.id), "2026-05-30T00:00:00+00:00")?;
	let newer = seed_conversation(&db, user, Some(artifact.id), "2026-05-31T00:00:00+00:00")?;
	// an unlinked chat updated even later is not a candidate
	let _unlinked = seed_conversation(&db, user, None, "2026-06-01T00:00:00+00:00")?;

	let listed = list_artifacts(&db, user)?;
	assert_eq!(listed[0].latest_conversation_id, Some(newer));

	// deleting the newest linked chat falls back to the older one
	delete_conversation(&db, user, newer)?;
	let listed = list_artifacts(&db, user)?;
	assert_eq!(listed[0].latest_conversation_id, Some(older));
	Ok(())
}

#[test]
fn ownership_hides_other_users_and_deleted_artifacts() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-ownership")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_payload("Mine")?,
	)?;

	assert!(list_artifacts(&db, other)?.is_empty());
	assert!(matches!(get_artifact(&db, other, artifact.id), Err(Error::NotFound(_))));
	assert!(matches!(
		update_artifact(&db, other, artifact.id, update_payload("Theirs")?),
		Err(Error::NotFound(_))
	));
	assert!(matches!(delete_artifact(&db, other, artifact.id), Err(Error::NotFound(_))));

	// the owner's artifact is still intact after the failed foreign writes
	assert_eq!(get_artifact(&db, owner, artifact.id)?.title.to_string(), "Mine");

	// once deleted, it is hidden from its owner too
	delete_artifact(&db, owner, artifact.id)?;
	assert!(matches!(get_artifact(&db, owner, artifact.id), Err(Error::NotFound(_))));
	assert!(matches!(
		update_artifact(&db, owner, artifact.id, update_payload("Again")?),
		Err(Error::NotFound(_))
	));
	assert!(matches!(delete_artifact(&db, owner, artifact.id), Err(Error::NotFound(_))));
	Ok(())
}

#[test]
fn folders_are_provisioned_and_isolated_per_user() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-folders")?;
	let alice = seed_user(&db, UserId::new());
	let bob = seed_user(&db, UserId::new());

	let alice_artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		alice,
		create_payload("Alice design")?,
	)?;
	let bob_artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		bob,
		create_payload("Bob design")?,
	)?;

	let alice_folder = artifact_dir(&data_dir, alice, alice_artifact.id)?;
	let bob_folder = artifact_dir(&data_dir, bob, bob_artifact.id)?;
	assert!(std::path::Path::new(alice_folder.as_ref().as_str()).exists());
	assert!(std::path::Path::new(bob_folder.as_ref().as_str()).exists());

	let alice_path = alice_folder.as_ref().as_str().to_string();
	let bob_path = bob_folder.as_ref().as_str().to_string();
	assert_eq!(
		alice_path,
		format!("{}/{}/artifacts/{}", data_dir.as_str(), alice, alice_artifact.id)
	);
	assert_eq!(bob_path, format!("{}/{}/artifacts/{}", data_dir.as_str(), bob, bob_artifact.id));
	assert_ne!(alice_path, bob_path);

	// a file in Alice's folder never shows up in Bob's
	write_test_file(&alice_path, "index.html", b"<h1>alice</h1>")?;
	let leaked = fs_handlers::safe_path(&bob_path, "index.html")?;
	assert!(!std::path::Path::new(leaked.as_str()).exists());

	// the same artifact id under another user still resolves to a separate folder
	let same_id_for_bob = artifact_dir(&data_dir, bob, alice_artifact.id)?;
	assert_ne!(same_id_for_bob.as_ref().as_str(), alice_path);
	Ok(())
}

#[test]
fn delete_unlinks_every_conversation_but_keeps_the_chats() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-unlink")?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Design")?,
	)?;

	let first = seed_conversation(&db, user, Some(artifact.id), "2026-05-30T00:00:00+00:00")?;
	let second = seed_conversation(&db, user, Some(artifact.id), "2026-05-31T00:00:00+00:00")?;
	let trashed = seed_conversation(&db, user, Some(artifact.id), "2026-05-29T00:00:00+00:00")?;
	let unlinked = seed_conversation(&db, user, None, "2026-06-01T00:00:00+00:00")?;
	delete_conversation(&db, user, trashed)?;

	delete_artifact(&db, user, artifact.id)?;

	assert_eq!(load_conversation(&db, user, first)?.artifact_id, None);
	assert_eq!(load_conversation(&db, user, second)?.artifact_id, None);
	assert_eq!(load_conversation(&db, user, unlinked)?.artifact_id, None);
	// no row at all, including the trashed one, still points at the artifact
	let linked_rows = db.count(
		"SELECT count(*) FROM conversations WHERE artifact_id = ?1",
		&[DbValue::Text(artifact.id.to_string())],
	)?;
	assert_eq!(linked_rows, 0);
	// the chats themselves survive (soft delete unlinks, never deletes)
	let live_chats = db.count(
		"SELECT count(*) FROM conversations WHERE user_id = ?1 AND deleted_at IS NULL",
		&[DbValue::Text(user.to_string())],
	)?;
	assert_eq!(live_chats, 3);
	Ok(())
}

#[test]
fn artifact_paths_are_derived_and_confined() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-paths")?;
	let user = seed_user(&db, UserId::new());
	let artifact_id = ArtifactId::new();

	let folder = artifact_dir(&data_dir, user, artifact_id)?;
	let path = folder.as_ref().as_str().to_string();
	assert!(path.starts_with(data_dir.as_str()));
	assert_eq!(path, format!("{}/{}/artifacts/{}", data_dir.as_str(), user, artifact_id));

	// a path relative to the folder stays confined and normalizes `.` away
	let relative = fs_handlers::validate_relative("assets/./app.css")?;
	assert_eq!(relative.as_str(), "assets/app.css");
	let full = fs_handlers::safe_path(&path, relative.as_str())?;
	assert!(full.as_str().starts_with(&path));

	// traversal out of the root is rejected before reaching the filesystem
	assert!(fs_handlers::validate_relative("../escape").is_err());
	assert!(fs_handlers::validate_relative("assets/../../escape").is_err());
	// an artifact id is a UUID, so it cannot carry traversal segments
	assert!(ArtifactId::parse("../../etc").is_err());
	Ok(())
}

#[test]
fn preview_file_serves_index_and_typed_assets() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-preview")?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Design")?,
	)?;
	let folder = artifact_dir(&data_dir, user, artifact.id)?;
	let base = folder.as_ref().as_str().to_string();

	write_test_file(&base, "index.html", b"<!doctype html><h1>hi</h1>")?;
	write_test_file(&base, "assets/app.css", b"body{}")?;
	write_test_file(&base, "assets/app.mjs", b"export {}")?;
	write_test_file(&base, "assets/icon.SVG", b"<svg></svg>")?;

	// empty path falls back to the folder's index.html
	let index = load_preview_file(&db, &data_dir, user, artifact.id, "")?;
	assert_eq!(index.bytes, b"<!doctype html><h1>hi</h1>");
	assert_eq!(index.media_type, PreviewMediaType::Html);

	let css = load_preview_file(&db, &data_dir, user, artifact.id, "assets/app.css")?;
	assert_eq!(css.media_type, PreviewMediaType::Css);
	assert_eq!(css.media_type.as_str(), "text/css");
	assert_eq!(css.bytes, b"body{}");

	// `.`/`..` normalize inside the folder, so a lexically-confined path works
	let mjs = load_preview_file(&db, &data_dir, user, artifact.id, "assets/../assets/app.mjs")?;
	assert_eq!(mjs.media_type, PreviewMediaType::JavaScript);

	// extension lookup is case-insensitive even though sniffing never saw these bytes
	let svg = load_preview_file(&db, &data_dir, user, artifact.id, "assets/icon.SVG")?;
	assert_eq!(svg.media_type, PreviewMediaType::Svg);

	// a missing file and a directory (no listing) both read as not found
	assert!(matches!(
		load_preview_file(&db, &data_dir, user, artifact.id, "missing.html"),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		load_preview_file(&db, &data_dir, user, artifact.id, "assets"),
		Err(Error::NotFound(_))
	));

	// traversal is rejected even when the escape target exists on disk
	let sibling = format!("{user}/artifacts/escape.txt");
	write_test_file(data_dir.as_str(), &sibling, b"secret")?;
	assert!(matches!(
		load_preview_file(&db, &data_dir, user, artifact.id, "../escape.txt"),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		load_preview_file(&db, &data_dir, user, artifact.id, "assets/../../escape.txt"),
		Err(Error::NotFound(_))
	));
	Ok(())
}

#[test]
fn preview_file_hides_foreign_and_deleted_artifacts() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-preview-owner")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_payload("Design")?,
	)?;
	let folder = artifact_dir(&data_dir, owner, artifact.id)?;
	write_test_file(folder.as_ref().as_str(), "index.html", b"<h1>mine</h1>")?;

	assert!(matches!(
		load_preview_file(&db, &data_dir, other, artifact.id, "index.html"),
		Err(Error::NotFound(_))
	));

	delete_artifact(&db, owner, artifact.id)?;
	assert!(matches!(
		load_preview_file(&db, &data_dir, owner, artifact.id, "index.html"),
		Err(Error::NotFound(_))
	));
	Ok(())
}

#[test]
fn preview_tokens_are_scoped_to_owner_artifact_and_lifetime() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-preview-token")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let secret = JwtSecret::try_new("p".repeat(64))?;
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_payload("Design")?,
	)?;
	let other_artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_payload("Other")?,
	)?;

	let minted = mint_preview_token(&db, owner, artifact.id, &secret)?;
	let token = minted.token;
	assert_eq!(verify_preview_token(&token, &secret, artifact.id)?.user_id, owner);
	let second = mint_preview_token(&db, owner, artifact.id, &secret)?;
	assert_ne!(minted.jti, second.jti);

	// The artifact id is part of the claim: the token does not open a sibling.
	assert!(matches!(
		verify_preview_token(&token, &secret, other_artifact.id),
		Err(Error::InvalidToken)
	));
	// A different signing key rejects the token.
	let wrong_secret = JwtSecret::try_new("q".repeat(64))?;
	assert!(verify_preview_token(&token, &wrong_secret, artifact.id).is_err());

	// Only the owner gets a token; a foreign artifact reads as not found.
	let foreign = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		other,
		create_payload("Theirs")?,
	)?;
	assert!(matches!(mint_preview_token(&db, owner, foreign.id, &secret), Err(Error::NotFound(_))));
	delete_artifact(&db, owner, artifact.id)?;
	assert!(matches!(
		mint_preview_token(&db, owner, artifact.id, &secret),
		Err(Error::NotFound(_))
	));

	// An expired token with the right audience is still rejected.
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-preview-expired")?;
	let owner = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_payload("Expired")?,
	)?;
	let claims = PreviewClaims {
		sub: owner,
		art: artifact.id,
		aud: PREVIEW_TOKEN_AUDIENCE.to_string(),
		exp: UnixSeconds::new(1),
		iat: UnixSeconds::new(1),
		jti: crate::core::models::auth::JwtId::new(),
		sv: SessionVersion::initial(),
	};
	let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes())
		.map_err(|e| Error::Auth(e.to_string()))?;
	let expired = PreviewToken::new(
		jsonwebtoken::encode(&jsonwebtoken::Header::default(), &claims, &key)
			.map_err(|e| Error::Auth(e.to_string()))?,
	);
	assert!(verify_preview_token(&expired, &secret, artifact.id).is_err());
	Ok(())
}

#[test]
fn preview_tokens_require_the_live_session_version() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-preview-session")?;
	let user = seed_user(&db, UserId::new());
	let secret = JwtSecret::try_new("p".repeat(64))?;
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Design")?,
	)?;

	let minted = mint_preview_token(&db, user, artifact.id, &secret)?;
	assert_eq!(verify_preview_session(&db, &minted.token, &secret, artifact.id)?.user_id, user);

	// A password reset bumps the generation: the live preview token is dead.
	db.execute(
		"UPDATE users SET session_version = session_version + 1 WHERE id = ?1",
		vec![DbValue::Text(user.to_string())],
	)?;
	assert!(matches!(
		verify_preview_session(&db, &minted.token, &secret, artifact.id),
		Err(Error::InvalidToken)
	));

	// A token without the `sv` claim fails decoding.
	let claims = serde_json::json!({
		"sub": user.to_string(),
		"art": artifact.id.to_string(),
		"aud": PREVIEW_TOKEN_AUDIENCE,
		"exp": 2_000_000_000usize,
		"iat": 1_700_000_000usize,
		"jti": crate::core::models::auth::JwtId::new().to_string(),
	});
	let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes())
		.map_err(|e| Error::Auth(e.to_string()))?;
	let legacy = PreviewToken::new(
		jsonwebtoken::encode(&jsonwebtoken::Header::default(), &claims, &key)
			.map_err(|e| Error::Auth(e.to_string()))?,
	);
	assert!(verify_preview_token(&legacy, &secret, artifact.id).is_err());
	Ok(())
}

#[test]
fn preview_media_type_maps_extensions() {
	let cases = [
		("index.html", "text/html"),
		("style.css", "text/css"),
		("app.js", "text/javascript"),
		("mod.mjs", "text/javascript"),
		("data.json", "application/json"),
		("icon.svg", "image/svg+xml"),
		("pix.png", "image/png"),
		("pix.jpg", "image/jpeg"),
		("pix.JPEG", "image/jpeg"),
		("pix.webp", "image/webp"),
		("pix.gif", "image/gif"),
		("font.woff", "font/woff"),
		("font.woff2", "font/woff2"),
		("font.ttf", "font/ttf"),
		("clip.mp3", "audio/mpeg"),
		("movie.mp4", "video/mp4"),
		("movie.webm", "video/webm"),
		("assets/nested/file.css", "text/css"),
	];
	for (path, expected) in cases {
		assert_eq!(PreviewMediaType::for_path(path).as_str(), expected, "{path}");
	}
	assert_eq!(PreviewMediaType::for_path("README").as_str(), "application/octet-stream");
	assert_eq!(PreviewMediaType::for_path("archive.tar.gz").as_str(), "application/octet-stream");
}

#[test]
fn trashed_list_is_owned_and_ordered() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-trashed-list")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());

	let first = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_payload("First")?,
	)?;
	let second = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_payload("Second")?,
	)?;
	create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		other,
		create_payload("Theirs")?,
	)?;

	delete_artifact(&db, owner, first.id)?;
	delete_artifact(&db, owner, second.id)?;

	// another account never sees the owner's trash
	assert!(list_trashed_artifacts(&db, other)?.is_empty());
	let trashed = list_trashed_artifacts(&db, owner)?;
	assert_eq!(trashed.len(), 2);
	// newest deletion first
	assert_eq!(trashed[0].id, second.id);
	assert_eq!(trashed[0].title.to_string(), "Second");
	assert_eq!(trashed[1].id, first.id);
	Ok(())
}

#[test]
fn restore_clears_deleted_at_single_and_bulk() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-restore")?;
	let user = seed_user(&db, UserId::new());
	let first = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("First")?,
	)?;
	let second = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Second")?,
	)?;

	delete_artifact(&db, user, first.id)?;
	delete_artifact(&db, user, second.id)?;
	assert!(list_artifacts(&db, user)?.is_empty());

	// an empty batch is a no-op
	assert_eq!(restore_artifacts_bulk(&db, user, &[])?, 0);

	// restoring one id brings back exactly that artifact
	assert_eq!(restore_artifacts_bulk(&db, user, &[first.id])?, 1);
	assert_eq!(get_artifact(&db, user, first.id)?.title.to_string(), "First");
	assert_eq!(list_trashed_artifacts(&db, user)?.len(), 1);

	// restoring the rest clears every deleted_at
	assert_eq!(restore_artifacts_bulk(&db, user, &[second.id])?, 1);
	assert!(list_trashed_artifacts(&db, user)?.is_empty());
	assert_eq!(list_artifacts(&db, user)?.len(), 2);

	// the folder survived the delete/restore cycle
	let folder = artifact_dir(&data_dir, user, first.id)?;
	assert!(std::path::Path::new(folder.as_ref().as_str()).exists());
	Ok(())
}

#[test]
fn restore_rejects_foreign_or_unknown_ids() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-restore-ownership")?;
	let owner = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		owner,
		create_payload("Mine")?,
	)?;
	delete_artifact(&db, owner, artifact.id)?;

	// foreign and unknown ids restore nothing and stay trashed
	assert_eq!(restore_artifacts_bulk(&db, other, &[artifact.id, ArtifactId::new()])?, 0);
	assert_eq!(list_trashed_artifacts(&db, owner)?.len(), 1);
	assert!(matches!(get_artifact(&db, other, artifact.id), Err(Error::NotFound(_))));
	Ok(())
}

#[test]
fn restore_cancels_the_pending_purge_job() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-restore-job")?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Design")?,
	)?;
	delete_artifact(&db, user, artifact.id)?;

	let jobs = |state: &str| -> Result<i64> {
		db.count(
			"SELECT count(*) FROM purge_jobs WHERE kind = 'artifact' AND target_id = ?1 AND state = ?2",
			&[DbValue::Text(artifact.id.to_string()), DbValue::Text(state.to_string())],
		)
	};
	assert_eq!(jobs("pending")?, 1);

	assert_eq!(restore_artifacts_bulk(&db, user, &[artifact.id])?, 1);
	assert_eq!(jobs("pending")?, 0);
	assert_eq!(jobs("cancelled")?, 1);
	Ok(())
}

#[test]
fn restore_refuses_a_purging_purge_job() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-restore-purging")?;
	let user = seed_user(&db, UserId::new());
	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		create_payload("Design")?,
	)?;
	delete_artifact(&db, user, artifact.id)?;

	// simulate the background purge having claimed the job
	db.execute(
		"UPDATE purge_jobs SET state = 'purging' WHERE kind = 'artifact' AND target_id = ?1",
		vec![DbValue::Text(artifact.id.to_string())],
	)?;

	assert_eq!(restore_artifacts_bulk(&db, user, &[artifact.id])?, 0);
	// the row stays trashed and the job stays claimed
	assert_eq!(list_trashed_artifacts(&db, user)?.len(), 1);
	assert!(matches!(get_artifact(&db, user, artifact.id), Err(Error::NotFound(_))));
	let purging = db.count(
		"SELECT count(*) FROM purge_jobs WHERE kind = 'artifact' AND target_id = ?1 AND state = 'purging'",
		&[DbValue::Text(artifact.id.to_string())],
	)?;
	assert_eq!(purging, 1);
	Ok(())
}

#[test]
fn bulk_payload_caps_the_id_list() -> Result<()> {
	assert!(BulkArtifactPayload::try_new(vec![ArtifactId::new(); MAX_BULK_ARTIFACTS]).is_ok());
	assert!(matches!(
		BulkArtifactPayload::try_new(vec![ArtifactId::new(); MAX_BULK_ARTIFACTS + 1]),
		Err(Error::Artifact(_))
	));
	Ok(())
}

// --- Links ---

#[test]
fn artifact_links_add_remove_list_round_trip() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-links-crud")?;
	let user = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();
	let design = create_artifact(&db, &data_dir, &limits, user, create_payload("Design")?)?;
	let mut system_payload = create_payload("System")?;
	system_payload.kind = ArtifactKind::DesignSystem;
	let system = create_artifact(&db, &data_dir, &limits, user, system_payload)?;
	let mut second_payload = create_payload("Second system")?;
	second_payload.kind = ArtifactKind::DesignSystem;
	let second = create_artifact(&db, &data_dir, &limits, user, second_payload)?;

	// adding the same link twice is a no-op, and the list holds one target
	add_artifact_link(&db, user, design.id, system.id)?;
	add_artifact_link(&db, user, design.id, system.id)?;
	let links = list_artifact_links(&db, user, design.id)?;
	assert_eq!(links.len(), 1);
	assert_eq!(links[0].id, system.id);
	assert_eq!(links[0].kind, ArtifactKind::DesignSystem);

	// an artifact carries at most one link: a second target reads as a conflict
	assert!(matches!(add_artifact_link(&db, user, design.id, second.id), Err(Error::Conflict(_))));

	// links are directional: the system has no outgoing link
	assert!(list_artifact_links(&db, user, system.id)?.is_empty());

	// after unlinking, the other target fits
	remove_artifact_link(&db, user, design.id, system.id)?;
	add_artifact_link(&db, user, design.id, second.id)?;
	assert_eq!(list_artifact_links(&db, user, design.id)?[0].id, second.id);

	// a link whose target sits in the trash never injects and hides from the
	// list; linking a new artifact replaces it without an explicit unlink
	delete_artifact(&db, user, second.id)?;
	let mut third_payload = create_payload("Third system")?;
	third_payload.kind = ArtifactKind::DesignSystem;
	let third = create_artifact(&db, &data_dir, &limits, user, third_payload)?;
	add_artifact_link(&db, user, design.id, third.id)?;
	let links = list_artifact_links(&db, user, design.id)?;
	assert_eq!(links.len(), 1);
	assert_eq!(links[0].id, third.id);

	remove_artifact_link(&db, user, design.id, third.id)?;
	assert!(list_artifact_links(&db, user, design.id)?.is_empty());
	assert!(matches!(
		remove_artifact_link(&db, user, design.id, third.id),
		Err(Error::NotFound(_))
	));
	Ok(())
}

#[test]
fn artifact_links_reject_self_foreign_and_deleted_endpoints() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-links-guards")?;
	let user = seed_user(&db, UserId::new());
	let other = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();
	let design = create_artifact(&db, &data_dir, &limits, user, create_payload("Design")?)?;
	let system = create_artifact(&db, &data_dir, &limits, user, create_payload("System")?)?;
	let foreign = create_artifact(&db, &data_dir, &limits, other, create_payload("Foreign")?)?;

	assert!(matches!(add_artifact_link(&db, user, design.id, design.id), Err(Error::Artifact(_))));
	assert!(matches!(add_artifact_link(&db, user, design.id, foreign.id), Err(Error::NotFound(_))));
	assert!(matches!(
		add_artifact_link(&db, other, foreign.id, design.id),
		Err(Error::NotFound(_))
	));

	// soft-deleting the target keeps the row but hides it from the list;
	// unlinking still works (the user may clear the link while the target
	// sits in the trash, before the purge cascades it away)
	add_artifact_link(&db, user, design.id, system.id)?;
	delete_artifact(&db, user, system.id)?;
	assert!(list_artifact_links(&db, user, design.id)?.is_empty());
	remove_artifact_link(&db, user, design.id, system.id)?;
	let rows = db.count("SELECT count(*) FROM artifact_links", &[])?;
	assert_eq!(rows, 0);
	Ok(())
}

#[test]
fn artifact_link_hard_delete_cascades_and_listing_needs_a_live_source() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-links-purge")?;
	let user = seed_user(&db, UserId::new());
	let limits = crate::core::models::config::StorageLimits::defaults();
	let design = create_artifact(&db, &data_dir, &limits, user, create_payload("Design")?)?;
	let system = create_artifact(&db, &data_dir, &limits, user, create_payload("System")?)?;
	add_artifact_link(&db, user, design.id, system.id)?;

	// a soft-deleted source reads as not found
	delete_artifact(&db, user, design.id)?;
	assert!(matches!(list_artifact_links(&db, user, design.id), Err(Error::NotFound(_))));
	assert!(matches!(add_artifact_link(&db, user, design.id, system.id), Err(Error::NotFound(_))));

	// the hard delete cascades the link rows away (the FK from migration 0012)
	db.execute(
		schemas::ARTIFACTS_PURGE_ONE,
		vec![DbValue::Text(design.id.to_string()), DbValue::Text(user.to_string())],
	)?;
	assert_eq!(db.count("SELECT count(*) FROM artifact_links", &[])?, 0);
	Ok(())
}
