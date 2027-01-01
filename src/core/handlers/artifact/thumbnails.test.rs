use super::{
	INDEX_FILE, MAX_SOURCE_ENTRIES, MAX_THUMBNAIL_BYTES, THUMBNAIL_FILE, load_fresh_thumbnail,
	load_or_capture_thumbnail, store_thumbnail,
};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			artifact::artifacts::{artifact_dir, create_artifact},
			filesystem::{self, ConfinedDir},
			storage::UserStorage,
		},
		models::{
			artifact::artifacts::{ArtifactId, ArtifactKind, ArtifactTitle, CreateArtifactPayload},
			auth::UserId,
			config::{DataDir, StorageLimits},
			filesystem::{ArtifactPath, SafePath},
		},
	},
	repository::db::Database,
	services::sandbox,
	utils::{TestDir, read_test_file, seed_user, write_test_file},
};
use std::{
	fs::File,
	os::unix::fs::symlink,
	time::{Duration as StdDuration, SystemTime},
};

struct Fixture {
	db: Database,
	data_dir: DataDir,
	_dir: TestDir,
	user: UserId,
	limits: StorageLimits,
	artifact_id: ArtifactId,
	folder: ArtifactPath,
}

fn make_fixture(name: &str) -> Result<Fixture> {
	let _dir = TestDir::named(name)?;
	let dir_str = _dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	let data_dir = DataDir::try_new(&dir_str)?;
	let user = seed_user(&db, UserId::new());
	let limits = StorageLimits::defaults();
	let artifact = create_artifact(
		&db,
		&data_dir,
		&limits,
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new("Design")?,
			kind: ArtifactKind::Design,
		},
	)?;
	let folder = artifact_dir(&data_dir, user, artifact.id)?;
	Ok(Fixture {
		db,
		data_dir,
		_dir,
		user,
		limits,
		artifact_id: artifact.id,
		folder,
	})
}

fn artifact_path(fixture: &Fixture, name: &str) -> String {
	format!("{}/{}", fixture.folder.as_ref().as_str(), name)
}

fn artifact_relative(fixture: &Fixture, name: &str) -> String {
	format!("{}/artifacts/{}/{}", fixture.user, fixture.artifact_id, name)
}

fn write_in_artifact(fixture: &Fixture, name: &str, bytes: &[u8]) -> Result<()> {
	write_test_file(fixture.data_dir.as_ref().as_str(), &artifact_relative(fixture, name), bytes)
}

fn set_mtime(path: &str, secs: u64) -> Result<()> {
	let file = File::options().write(true).open(path)?;
	file.set_modified(SystemTime::UNIX_EPOCH + StdDuration::from_secs(secs))?;
	Ok(())
}

fn open_folder(fixture: &Fixture) -> Result<ConfinedDir> {
	ConfinedDir::open_trusted(fixture.folder.as_ref())
}

#[test]
fn fresh_stored_thumbnail_is_served_from_disk() -> Result<()> {
	let fixture = make_fixture("frammy-thumbnails-fresh")?;
	write_in_artifact(&fixture, INDEX_FILE, b"<h1>design</h1>")?;
	write_in_artifact(&fixture, THUMBNAIL_FILE, b"stored-png")?;
	set_mtime(&artifact_path(&fixture, INDEX_FILE), 1_000)?;
	set_mtime(&artifact_path(&fixture, THUMBNAIL_FILE), 2_000)?;

	let thumbnail = load_or_capture_thumbnail(
		&fixture.db,
		&fixture.data_dir,
		&fixture.limits,
		fixture.user,
		fixture.artifact_id,
	)?
	.expect("fresh stored thumbnail");
	assert_eq!(thumbnail.png, b"stored-png");
	Ok(())
}

#[test]
fn newest_source_mtime_skips_hidden_files_and_marks_an_older_thumbnail_stale() -> Result<()> {
	let fixture = make_fixture("frammy-thumbnails-freshness")?;
	write_in_artifact(&fixture, INDEX_FILE, b"<h1>design</h1>")?;
	write_in_artifact(&fixture, "style.css", b"body{}")?;
	write_in_artifact(&fixture, THUMBNAIL_FILE, b"stored-png")?;
	set_mtime(&artifact_path(&fixture, INDEX_FILE), 1_000)?;
	set_mtime(&artifact_path(&fixture, "style.css"), 1_500)?;
	// The hidden thumbnail is newer than every source file, yet it must not
	// count as a source itself.
	set_mtime(&artifact_path(&fixture, THUMBNAIL_FILE), 9_000)?;

	let dir = open_folder(&fixture)?;
	let newest =
		filesystem::newest_regular_modified_from(&dir, MAX_SOURCE_ENTRIES)?.expect("newest mtime");
	assert_eq!(newest.timestamp(), 1_500);
	assert_eq!(load_fresh_thumbnail(&dir, newest), Some(b"stored-png".to_vec()));

	// A source file newer than the stored thumbnail makes it stale.
	set_mtime(&artifact_path(&fixture, "style.css"), 10_000)?;
	let newest =
		filesystem::newest_regular_modified_from(&dir, MAX_SOURCE_ENTRIES)?.expect("newest mtime");
	assert_eq!(newest.timestamp(), 10_000);
	assert_eq!(load_fresh_thumbnail(&dir, newest), None);

	// A missing stored thumbnail is stale as well.
	let no_thumbnail = make_fixture("frammy-thumbnails-missing-png")?;
	write_in_artifact(&no_thumbnail, INDEX_FILE, b"<h1>design</h1>")?;
	let dir = open_folder(&no_thumbnail)?;
	let newest =
		filesystem::newest_regular_modified_from(&dir, MAX_SOURCE_ENTRIES)?.expect("newest mtime");
	assert_eq!(load_fresh_thumbnail(&dir, newest), None);
	Ok(())
}

#[test]
fn missing_page_and_non_regular_thumbnail_read_as_none() -> Result<()> {
	// No index.html: even with a stored thumbnail on disk, an empty artifact
	// has no card image to serve.
	let empty = make_fixture("frammy-thumbnails-no-page")?;
	write_in_artifact(&empty, THUMBNAIL_FILE, b"stored-png")?;
	assert!(
		load_or_capture_thumbnail(
			&empty.db,
			&empty.data_dir,
			&empty.limits,
			empty.user,
			empty.artifact_id
		)?
		.is_none()
	);

	// A directory or symlink named `.thumbnail.png` is not a thumbnail.
	let directory = make_fixture("frammy-thumbnails-dir-png")?;
	write_in_artifact(&directory, INDEX_FILE, b"<h1>design</h1>")?;
	filesystem::create_root_dir(&filesystem::safe_path(
		directory.folder.as_ref().as_str(),
		THUMBNAIL_FILE,
	)?)?;
	let dir = open_folder(&directory)?;
	let newest =
		filesystem::newest_regular_modified_from(&dir, MAX_SOURCE_ENTRIES)?.expect("newest mtime");
	assert_eq!(load_fresh_thumbnail(&dir, newest), None);

	let symlinked = make_fixture("frammy-thumbnails-symlink-png")?;
	write_in_artifact(&symlinked, INDEX_FILE, b"<h1>design</h1>")?;
	symlink(artifact_path(&symlinked, INDEX_FILE), artifact_path(&symlinked, THUMBNAIL_FILE))?;
	let dir = open_folder(&symlinked)?;
	let newest =
		filesystem::newest_regular_modified_from(&dir, MAX_SOURCE_ENTRIES)?.expect("newest mtime");
	assert_eq!(load_fresh_thumbnail(&dir, newest), None);
	Ok(())
}

#[test]
fn storing_the_thumbnail_counts_toward_account_usage() -> Result<()> {
	let fixture = make_fixture("frammy-thumbnails-usage")?;
	write_in_artifact(&fixture, INDEX_FILE, b"page")?;
	store_thumbnail(&fixture.data_dir, &fixture.limits, fixture.user, &fixture.folder, b"123456")?;

	let stored = read_test_file(
		fixture.data_dir.as_ref().as_str(),
		&artifact_relative(&fixture, THUMBNAIL_FILE),
		MAX_THUMBNAIL_BYTES,
	)?;
	assert_eq!(stored, b"123456");
	let storage = UserStorage::for_user(&fixture.data_dir, fixture.user, &fixture.limits)?;
	let (bytes, entries) = storage
		.with_lock(|guard| Ok((guard.used_bytes().value(), guard.used_entries().value())))?;
	assert_eq!(bytes, 10);
	// the two artifact folders plus index.html and .thumbnail.png
	assert_eq!(entries, 4);
	Ok(())
}

#[test]
fn capture_writes_a_fresh_thumbnail_when_a_browser_and_sandbox_are_available() -> Result<()> {
	if !sandbox::available() {
		return Ok(());
	}
	let fixture = make_fixture("frammy-thumbnails-capture")?;
	write_in_artifact(
		&fixture,
		INDEX_FILE,
		b"<!doctype html><body style=\"background:#eee\"><h1>thumb</h1></body>",
	)?;
	let Some(thumbnail) = load_or_capture_thumbnail(
		&fixture.db,
		&fixture.data_dir,
		&fixture.limits,
		fixture.user,
		fixture.artifact_id,
	)?
	else {
		// no headless browser installed: the same skip rule as render_preview
		return Ok(());
	};
	let decoded =
		image::load_from_memory(&thumbnail.png).map_err(|e| Error::Image(e.to_string()))?;
	assert_eq!(decoded.width(), 960);
	assert_eq!(decoded.height(), 600);

	let stored = read_test_file(
		fixture.data_dir.as_ref().as_str(),
		&artifact_relative(&fixture, THUMBNAIL_FILE),
		MAX_THUMBNAIL_BYTES,
	)?;
	assert_eq!(stored, thumbnail.png);

	// The next call serves the stored PNG without capturing again.
	set_mtime(&artifact_path(&fixture, INDEX_FILE), 1_000)?;
	let next = load_or_capture_thumbnail(
		&fixture.db,
		&fixture.data_dir,
		&fixture.limits,
		fixture.user,
		fixture.artifact_id,
	)?
	.expect("stored thumbnail");
	assert_eq!(next.png, stored);
	Ok(())
}
