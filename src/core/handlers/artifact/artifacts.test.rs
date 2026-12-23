use super::{
	artifact_dir, create_artifact, delete_artifact, get_artifact, list_artifacts, update_artifact,
};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{chat::conversations::delete_conversation, filesystem as fs_handlers},
		models::{
			artifact::artifacts::{
				ArtifactId, ArtifactKind, ArtifactTitle, CreateArtifactPayload,
				UpdateArtifactPayload,
			},
			auth::UserId,
			chat::conversations::{Conversation, ConversationId},
			config::DataDir,
			filesystem::SafePath,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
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
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text(updated_at.to_string()),
		],
	)?;
	Ok(id)
}

fn load_conversation(db: &Database, id: ConversationId) -> Result<Conversation> {
	db.get_record::<Conversation>(
		schemas::CONVERSATIONS_FIND_BY_ID,
		vec![DbValue::Text(id.to_string())],
	)?
	.ok_or_else(|| Error::NotFound("conversation not found".to_string()))
}

#[test]
fn create_list_get_patch_delete_round_trips() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-crud")?;
	let user = UserId::new();

	let created = create_artifact(&db, &data_dir, user, create_payload("  Landing page  ")?)?;
	assert_eq!(created.title.to_string(), "Landing page");
	assert_eq!(created.kind, ArtifactKind::Design);
	assert_eq!(created.user_id, user);

	let folder = artifact_dir(&data_dir, user, created.id)?;
	assert!(fs_handlers::check_path_exists(folder.as_ref()));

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
	assert!(fs_handlers::check_path_exists(folder.as_ref()));
	Ok(())
}

#[test]
fn list_includes_the_latest_linked_live_conversation() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-latest-chat")?;
	let user = UserId::new();
	let artifact = create_artifact(&db, &data_dir, user, create_payload("Design")?)?;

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
	let owner = UserId::new();
	let other = UserId::new();
	let artifact = create_artifact(&db, &data_dir, owner, create_payload("Mine")?)?;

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
	let alice = UserId::new();
	let bob = UserId::new();

	let alice_artifact = create_artifact(&db, &data_dir, alice, create_payload("Alice design")?)?;
	let bob_artifact = create_artifact(&db, &data_dir, bob, create_payload("Bob design")?)?;

	let alice_folder = artifact_dir(&data_dir, alice, alice_artifact.id)?;
	let bob_folder = artifact_dir(&data_dir, bob, bob_artifact.id)?;
	assert!(fs_handlers::check_path_exists(alice_folder.as_ref()));
	assert!(fs_handlers::check_path_exists(bob_folder.as_ref()));

	let alice_path = alice_folder.as_ref().as_str().to_string();
	let bob_path = bob_folder.as_ref().as_str().to_string();
	assert_eq!(
		alice_path,
		format!("{}/{}/artifacts/{}", data_dir.as_str(), alice, alice_artifact.id)
	);
	assert_eq!(bob_path, format!("{}/{}/artifacts/{}", data_dir.as_str(), bob, bob_artifact.id));
	assert_ne!(alice_path, bob_path);

	// a file in Alice's folder never shows up in Bob's
	fs_handlers::write_file_under(&alice_path, "index.html", b"<h1>alice</h1>")?;
	let leaked = fs_handlers::safe_path(&bob_path, "index.html")?;
	assert!(!fs_handlers::check_path_exists(&leaked));

	// the same artifact id under another user still resolves to a separate folder
	let same_id_for_bob = artifact_dir(&data_dir, bob, alice_artifact.id)?;
	assert_ne!(same_id_for_bob.as_ref().as_str(), alice_path);
	Ok(())
}

#[test]
fn delete_unlinks_every_conversation_but_keeps_the_chats() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-artifacts-test-unlink")?;
	let user = UserId::new();
	let artifact = create_artifact(&db, &data_dir, user, create_payload("Design")?)?;

	let first = seed_conversation(&db, user, Some(artifact.id), "2026-05-30T00:00:00+00:00")?;
	let second = seed_conversation(&db, user, Some(artifact.id), "2026-05-31T00:00:00+00:00")?;
	let trashed = seed_conversation(&db, user, Some(artifact.id), "2026-05-29T00:00:00+00:00")?;
	let unlinked = seed_conversation(&db, user, None, "2026-06-01T00:00:00+00:00")?;
	delete_conversation(&db, user, trashed)?;

	delete_artifact(&db, user, artifact.id)?;

	assert_eq!(load_conversation(&db, first)?.artifact_id, None);
	assert_eq!(load_conversation(&db, second)?.artifact_id, None);
	assert_eq!(load_conversation(&db, unlinked)?.artifact_id, None);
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
	let (_db, data_dir, _dir) = open_store("frammy-artifacts-test-paths")?;
	let user = UserId::new();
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
