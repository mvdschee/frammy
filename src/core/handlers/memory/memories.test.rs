use crate::{
	Error,
	core::{
		handlers::{memory::memories, storage::UserStorage},
		models::{
			auth::UserId,
			filesystem::SafePath,
			memory::memories::{
				IMPORT_MAX_FILES, ImportMemoriesPayload, ImportedFile, MemoryContent, MemoryFile,
				MemoryPath, TOTAL_MAX_BYTES,
			},
		},
	},
	utils::TestDir,
};

/// A scratch dir per test, with the memories root pre-created the way
/// `memories_dir` would build it. Returns the `TestDir` guard alongside the
/// root: bind it with `_dir` (never a wildcard), because a discarded guard is
/// dropped immediately and takes the tree with it before the test runs.
fn temp_root(name: &str) -> crate::Result<(TestDir, SafePath)> {
	let dir = TestDir::named(&format!("frammy-memories-test-{}", name)).unwrap();
	let root = dir.child(&format!("{}", UserId::new())).unwrap().join("memories");
	std::fs::create_dir_all(&root)?;
	let root_str = root.to_str().ok_or_else(|| Error::Config("non-utf8 temp dir".to_string()))?;
	Ok((dir, SafePath::new(root_str)?))
}

/// A storage scope rooted at the account directory above a memories root.
fn test_storage(root: &SafePath) -> UserStorage {
	let raw = root.as_str();
	let parent = raw.rsplit_once('/').map(|(parent, _)| parent).unwrap_or(raw);
	let user_root = SafePath::new(parent).expect("parent of memories root");
	UserStorage::from_root(
		UserId::new(),
		user_root,
		crate::core::handlers::storage::Quota::from_limits(
			&crate::core::models::config::StorageLimits::defaults(),
		),
	)
}

fn write(root: &SafePath, path: &str, content: &str) -> Result<MemoryFile, Error> {
	let path = MemoryPath::try_new(path)?;
	let content = MemoryContent::try_new(content)?;
	memories::write_memory_file(&test_storage(root), path, content)
}

fn read(root: &SafePath, path: &str) -> Result<MemoryFile, Error> {
	memories::read_memory_file(root, MemoryPath::try_new(path)?)
}

fn delete(root: &SafePath, path: &str) -> Result<(), Error> {
	memories::delete_memory_file(&test_storage(root), MemoryPath::try_new(path)?)
}

#[test]
fn round_trips_a_memory_file() -> Result<(), Error> {
	let (_dir, root) = temp_root("roundtrip")?;

	let written = write(&root, "people/jane.md", "# Jane\n\nColleague [[sam]]")?;
	assert_eq!(written.path.as_str(), "people/jane.md");

	let files = memories::list_memory_files(&root)?;
	assert_eq!(files.len(), 1);
	assert_eq!(files[0].path.as_str(), "people/jane.md");
	assert!(files[0].content.contains("[[sam]]"));

	let read = read(&root, "people/jane.md")?;
	assert_eq!(read.content, written.content);

	delete(&root, "people/jane.md")?;
	assert!(memories::list_memory_files(&root)?.is_empty());
	Ok(())
}

#[test]
fn prunes_empty_directories_after_delete() -> Result<(), Error> {
	let (_dir, root) = temp_root("prune")?;

	write(&root, "people/jane.md", "colleague")?;
	delete(&root, "people/jane.md")?;

	// the people/ folder must be gone, not left empty
	let people = root.as_str().to_string() + "/people";
	assert!(!std::path::Path::new(&people).exists());
	Ok(())
}

#[test]
fn rejects_traversal_and_bad_paths() -> Result<(), Error> {
	let (_dir, root) = temp_root("reject")?;

	for bad in [
		"../escape.md",
		"people/../..//escape.md",
		"notes.txt",
		".hidden.md",
		"a/b/c/d/e.md",
		// off-taxonomy: not profile.md and not in a known folder
		"random.md",
		"misc/note.md",
		"people.md",
		// deeper than the tree's depth bound
		"topics/cooking/spicy.md",
	] {
		assert!(write(&root, bad, "x").is_err(), "expected {bad} to be rejected");
		assert!(delete(&root, bad).is_err(), "expected {bad} to be rejected");
	}
	assert!(memories::list_memory_files(&root)?.is_empty());
	Ok(())
}

#[test]
fn accepts_the_full_taxonomy() -> Result<(), Error> {
	let (_dir, root) = temp_root("taxonomy")?;

	for path in [
		"profile.md",
		"people/jane.md",
		"projects/alpha.md",
		"topics/cooking.md",
		"areas/health.md",
	] {
		assert!(write(&root, path, "x").is_ok(), "expected {path} to be allowed");
	}
	Ok(())
}

#[test]
fn an_absent_tree_reads_as_empty() -> Result<(), Error> {
	let (dir, _root) = temp_root("absent")?;
	// a root under a different user id: never created
	let other = SafePath::new(&format!("{}/nobody/memories", dir.path_str())).unwrap();
	assert!(memories::list_memory_files(&other)?.is_empty());
	Ok(())
}

#[test]
fn the_prompt_block_renders_paths_and_content() -> Result<(), Error> {
	let (_dir, root) = temp_root("prompt")?;

	write(&root, "people/jane.md", "The user's colleague")?;
	write(&root, "profile.md", "A short self description")?;
	let block = memories::content_block(&root)?;

	assert!(block.contains("### people/jane.md"));
	assert!(block.contains("The user's colleague"));
	assert!(block.contains("### profile.md"));
	Ok(())
}

#[test]
fn the_prompt_block_strips_frontmatter() -> Result<(), Error> {
	let (_dir, root) = temp_root("frontmatter")?;

	write(
		&root,
		"people/jane.md",
		"---\nname: \"jane\"\ndescription: \"a colleague\"\n---\n\nJane works with the user",
	)?;
	let block = memories::content_block(&root)?;

	assert!(block.contains("### people/jane.md"));
	assert!(block.contains("Jane works with the user"));
	assert!(!block.contains("name: \"jane\""));
	assert!(!block.contains("description: \"a colleague\""));
	Ok(())
}

#[test]
fn the_prompt_block_is_empty_without_memories() -> Result<(), Error> {
	let (_dir, root) = temp_root("empty-prompt")?;
	assert_eq!(memories::content_block(&root)?, "");
	Ok(())
}

#[test]
fn the_profile_block_carries_profile_md_only() -> Result<(), Error> {
	let (_dir, root) = temp_root("profile")?;

	// no profile yet: empty, not an error
	assert_eq!(memories::profile_block(&root, 10_000)?, "");

	write(&root, "profile.md", "Short persona notes")?;
	write(&root, "people/jane.md", "colleague")?;
	assert_eq!(memories::profile_block(&root, 10_000)?, "Short persona notes");
	Ok(())
}

#[test]
fn the_index_block_lists_memory_paths() -> Result<(), Error> {
	let (_dir, root) = temp_root("index")?;

	write(
		&root,
		"people/jane.md",
		"---\nname: \"jane\"\ndescription: \"A colleague\"\n---\n\n- notes",
	)?;
	write(&root, "topics/cooking.md", "- likes spicy food")?;

	let index = memories::index_block(&root)?;
	assert_eq!(index, "- people/jane.md\n- topics/cooking.md");
	Ok(())
}

// --- import ---

fn imported(path: &str, content: &str) -> ImportedFile {
	ImportedFile::try_new(
		path.to_string(),
		MemoryContent::try_new(content).expect("test import content fits"),
	)
	.expect("valid test import file")
}

#[test]
fn import_maps_foreign_paths_into_the_taxonomy() -> Result<(), Error> {
	let (_dir, root) = temp_root("import-map")?;

	let report = memories::import_memory_files(
		&test_storage(&root),
		&[
			// a foreign export's shape: case-odd folders, unknown groups
			imported("Profile.md", "self description"),
			imported("People/Jane.md", "colleague"),
			imported("Work/notes.md", "job notes"),
			imported("loose.md", "no folder at all"),
			imported("people\\windows-style.md", "backslash path"),
		],
	)?;

	assert_eq!(report.imported.len(), 5);
	assert_eq!(report.skipped.len(), 0);

	let files = memories::list_memory_files(&root)?;
	let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
	assert!(paths.contains(&"profile.md"));
	assert!(paths.contains(&"people/Jane.md"));
	assert!(paths.contains(&"topics/notes.md"));
	assert!(paths.contains(&"topics/loose.md"));
	assert!(paths.contains(&"people/windows-style.md"));
	Ok(())
}

#[test]
fn import_skips_unusable_files_without_failing_the_batch() -> Result<(), Error> {
	let (_dir, root) = temp_root("import-skip")?;

	let report = memories::import_memory_files(
		&test_storage(&root),
		&[
			imported("notes.txt", "not markdown"),
			imported(".hidden.md", "dot file"),
			imported("", "empty path"),
			imported("good.md", "lands under topics/"),
			// an over-deep foreign path still lands: flattened under topics/
			imported("a/b/c/d/e.md", "flattened"),
		],
	)?;

	assert_eq!(report.imported.len(), 2);
	assert_eq!(report.imported[0].path.as_str(), "topics/good.md");
	assert_eq!(report.imported[1].path.as_str(), "topics/e.md");
	assert_eq!(report.skipped.len(), 3);
	Ok(())
}

#[test]
fn import_enforces_the_tree_caps() -> Result<(), Error> {
	let (_dir, root) = temp_root("import-caps")?;
	let storage = test_storage(&root);

	// an oversized batch is rejected before any write
	let mut too_many = Vec::new();
	for i in 0..(IMPORT_MAX_FILES + 10) {
		too_many.push(imported(&format!("bulk{i}.md"), &format!("- note {i}")));
	}
	assert!(matches!(ImportMemoriesPayload::try_new(too_many.clone()), Err(Error::Chat(_))));
	assert!(matches!(memories::import_memory_files(&storage, &too_many), Err(Error::Chat(_))));
	assert!(memories::list_memory_files(&root)?.is_empty());

	// final-tree file cap: fill to MAX_FILES - 1, then only one new file fits
	for i in 0..(memories::MAX_FILES - 1) {
		write(&root, &format!("topics/n{i}.md"), "- note")?;
	}
	let report = memories::import_memory_files(
		&storage,
		&[imported("a.md", "- a"), imported("b.md", "- b")],
	)?;
	assert_eq!(report.imported.len(), 1);
	assert_eq!(report.skipped.len(), 1);
	assert!(report.skipped[0].reason.contains("at most"));

	// the per-file cap lives in the payload/content type
	let large = "x".repeat(memories::FILE_MAX_BYTES + 1);
	let body = format!(r#"{{"files":[{{"path":"big.md","content":"{large}"}}]}}"#);
	assert!(serde_json::from_str::<ImportMemoriesPayload>(&body).is_err());

	// the payload count and path length caps reject before any write
	let mut entries = Vec::new();
	for i in 0..=IMPORT_MAX_FILES {
		entries.push(serde_json::json!({ "path": format!("f{i}.md"), "content": "x" }));
	}
	let body = serde_json::json!({ "files": entries }).to_string();
	assert!(serde_json::from_str::<ImportMemoriesPayload>(&body).is_err());
	let long_path = "a".repeat(2000);
	let body = serde_json::json!({ "files": [{ "path": long_path, "content": "x" }] }).to_string();
	assert!(serde_json::from_str::<ImportMemoriesPayload>(&body).is_err());
	assert!(ImportedFile::try_new(long_path, MemoryContent::try_new("x")?).is_err());

	// aggregate bytes are validated before any write
	let half = "x".repeat(memories::FILE_MAX_BYTES);
	let body = format!(
		r#"{{"files":[{{"path":"a.md","content":"{half}"}},{{"path":"b.md","content":"{half}"}},{{"path":"c.md","content":"{half}"}},{{"path":"d.md","content":"{half}"}},{{"path":"e.md","content":"{half}"}}]}}"#
	);
	assert!(serde_json::from_str::<ImportMemoriesPayload>(&body).is_err());
	const {
		assert!(TOTAL_MAX_BYTES >= memories::FILE_MAX_BYTES * 4);
	}
	Ok(())
}

#[test]
fn import_overwrites_existing_paths_without_duplicates() -> Result<(), Error> {
	let (_dir, root) = temp_root("import-overwrite")?;
	write(&root, "people/jane.md", "old content")?;
	// people/jane.md overwrites the existing tree entry; Work/jane.md and
	// Other/jane.md both collapse to topics/jane.md, so the last wins and the
	// earlier entry is reported skipped without double-counting bytes.
	let report = memories::import_memory_files(
		&test_storage(&root),
		&[
			imported("people/jane.md", "new content"),
			imported("Work/jane.md", "first topic"),
			imported("Other/jane.md", "last topic"),
		],
	)?;

	assert_eq!(report.imported.len(), 2);
	assert_eq!(report.skipped.len(), 1);
	assert_eq!(report.skipped[0].reason, "duplicate destination");
	let files = memories::list_memory_files(&root)?;
	assert_eq!(files.len(), 2);
	let people = files.iter().find(|f| f.path.as_str() == "people/jane.md").expect("people file");
	assert_eq!(people.content, "new content");
	let topic = files.iter().find(|f| f.path.as_str() == "topics/jane.md").expect("topic file");
	assert_eq!(topic.content, "last topic");
	Ok(())
}

#[test]
fn import_accounts_overwrites_with_replacement_sizes() -> Result<(), Error> {
	let (_dir, root) = temp_root("import-overwrite-growth")?;
	let storage = test_storage(&root);

	// 10 x 25_000 bytes = 250_000 bytes, 12_144 bytes under the tree cap
	for i in 0..10 {
		write(&root, &format!("topics/f{i}.md"), &"x".repeat(25_000))?;
	}

	// overwriting one file with the per-file maximum grows the tree by
	// 40_536 bytes, past the cap: skipped with the byte reason
	let report = memories::import_memory_files(
		&storage,
		&[imported("topics/f0.md", &"y".repeat(memories::FILE_MAX_BYTES))],
	)?;
	assert_eq!(report.imported.len(), 0);
	assert_eq!(report.skipped.len(), 1);
	assert!(report.skipped[0].reason.contains("must not exceed"));

	// a smaller overwrite (growth 7_000) fits the exact replacement delta
	let report =
		memories::import_memory_files(&storage, &[imported("topics/f0.md", &"z".repeat(32_000))])?;
	assert_eq!(report.imported.len(), 1);
	assert_eq!(report.skipped.len(), 0);
	assert_eq!(read(&root, "topics/f0.md")?.content.len(), 32_000);
	Ok(())
}

#[test]
fn restore_never_replaces_a_racing_live_write() -> Result<(), Error> {
	let (_dir, root) = temp_root("restore-race")?;
	let storage = test_storage(&root);
	let path = MemoryPath::try_new("people/jane.md")?;
	memories::write_memory_file(&storage, path.clone(), MemoryContent::try_new("old content")?)?;
	memories::delete_memory_file(&storage, path.clone())?;

	let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
	let restoring = storage.clone();
	let restoring_barrier = std::sync::Arc::clone(&barrier);
	let restore_path = path.clone();
	let restore_handle = std::thread::spawn(move || {
		restoring_barrier.wait();
		memories::restore_memory_file(&restoring, restore_path)
	});
	let writing = storage.clone();
	let writing_barrier = std::sync::Arc::clone(&barrier);
	let write_path = path.clone();
	let write_handle = std::thread::spawn(move || {
		writing_barrier.wait();
		memories::write_memory_file(
			&writing,
			write_path,
			MemoryContent::try_new("new content").expect("new content"),
		)
	});

	let restored = restore_handle.join().expect("restore thread");
	let written = write_handle.join().expect("write thread");
	assert!(written.is_ok(), "the racing write must land: {written:?}");
	assert!(
		restored.is_ok() || matches!(restored, Err(Error::Chat(_))),
		"restore either succeeds before the write or refuses a live file: {restored:?}"
	);
	// If restore ran second it refused instead of replacing the new content.
	assert_eq!(read(&root, "people/jane.md")?.content, "new content");
	Ok(())
}

// --- export ---

#[test]
fn export_zips_one_entry_per_memory_file() -> Result<(), Error> {
	let (_dir, root) = temp_root("export")?;

	write(&root, "profile.md", "self description")?;
	write(&root, "people/jane.md", "colleague")?;

	let bytes = memories::export_memory_zip(&root)?;
	assert!(bytes.starts_with(&[0x50, 0x4B]), "zip magic bytes");

	// the archive parses and holds exactly the two files' contents
	let mut reader = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
		.map_err(|e| Error::FileSystem(format!("test archive unreadable: {e}")))?;
	assert_eq!(reader.len(), 2);

	let mut entry = reader.by_name("profile.md").unwrap();
	let mut content = String::new();
	std::io::Read::read_to_string(&mut entry, &mut content)
		.map_err(|e| Error::FileSystem(format!("test entry not UTF-8: {e}")))?;
	assert_eq!(content, "self description");
	Ok(())
}

#[test]
fn export_of_an_empty_tree_is_a_valid_empty_archive() -> Result<(), Error> {
	let (_dir, root) = temp_root("export-empty")?;
	let bytes = memories::export_memory_zip(&root)?;
	let reader = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
		.map_err(|e| Error::FileSystem(format!("test archive unreadable: {e}")))?;
	assert_eq!(reader.len(), 0);
	Ok(())
}

// --- trash ---

#[test]
fn a_delete_trashes_and_the_undo_restores_the_file() -> Result<(), Error> {
	let (_dir, root) = temp_root("trash-restore")?;

	let written = write(&root, "people/jane.md", "# Jane\n\nColleague [[sam]]")?;
	delete(&root, "people/jane.md")?;
	assert!(memories::list_memory_files(&root)?.is_empty());
	// a second delete on the same path stays not-found
	assert!(delete(&root, "people/jane.md").is_err());

	memories::restore_memory_file(&test_storage(&root), MemoryPath::try_new("people/jane.md")?)?;
	assert_eq!(read(&root, "people/jane.md")?.content, written.content);
	// the trash is empty again, so a second restore is a not-found
	assert!(
		memories::restore_memory_file(&test_storage(&root), MemoryPath::try_new("people/jane.md")?)
			.is_err()
	);
	Ok(())
}

#[test]
fn the_trash_never_shows_in_listings_or_the_index() -> Result<(), Error> {
	let (_dir, root) = temp_root("trash-hidden")?;

	write(&root, "people/jane.md", "colleague")?;
	delete(&root, "people/jane.md")?;
	assert!(memories::list_memory_files(&root)?.is_empty());
	assert_eq!(memories::index_block(&root)?, "");
	Ok(())
}

#[test]
fn a_restore_is_blocked_while_the_path_is_live() -> Result<(), Error> {
	let (_dir, root) = temp_root("trash-blocked")?;

	write(&root, "people/jane.md", "old content")?;
	delete(&root, "people/jane.md")?;
	write(&root, "people/jane.md", "new content")?;

	// the live file wins: the restore fails and the trash copy stays
	assert!(
		memories::restore_memory_file(&test_storage(&root), MemoryPath::try_new("people/jane.md")?)
			.is_err()
	);
	assert_eq!(read(&root, "people/jane.md")?.content, "new content");
	Ok(())
}

#[test]
fn the_trash_list_shows_each_path_once_newest_first() -> Result<(), Error> {
	let (_dir, root) = temp_root("trash-list")?;

	write(&root, "people/jane.md", "colleague")?;
	delete(&root, "people/jane.md")?;
	std::thread::sleep(std::time::Duration::from_millis(3));
	write(&root, "profile.md", "self description")?;
	delete(&root, "profile.md")?;

	let listed = memories::list_trash(&root)?;
	assert_eq!(listed.len(), 2);
	// newest deletion first
	assert_eq!(listed[0].path.as_str(), "profile.md");
	assert!(
		listed[1].path.as_str() == "people/jane.md" && listed[1].deleted_at < listed[0].deleted_at
	);

	// a restore takes the row out of the list
	memories::restore_memory_file(&test_storage(&root), MemoryPath::try_new("profile.md")?)?;
	let listed = memories::list_trash(&root)?;
	assert_eq!(listed.len(), 1);
	assert_eq!(listed[0].path.as_str(), "people/jane.md");

	// the same path deleted twice lists once, with the newest delete time:
	// restore back in, then delete again into a second timestamp dir
	memories::restore_memory_file(&test_storage(&root), MemoryPath::try_new("people/jane.md")?)?;
	std::thread::sleep(std::time::Duration::from_millis(3));
	delete(&root, "people/jane.md")?;
	let listed = memories::list_trash(&root)?;
	assert_eq!(listed.len(), 1);
	assert_eq!(listed[0].path.as_str(), "people/jane.md");
	Ok(())
}

#[test]
fn the_purge_removes_only_expired_trash() -> Result<(), Error> {
	let (dir, root) = temp_root("trash-purge")?;

	write(&root, "people/jane.md", "expired")?;
	write(&root, "topics/cooking.md", "kept")?;
	delete(&root, "people/jane.md")?;
	// the two trash timestamps must be distinct directories for this test
	std::thread::sleep(std::time::Duration::from_millis(3));
	delete(&root, "topics/cooking.md")?;

	// backdate the first timestamp directory past the cutoff by renaming it
	let trash = root.as_str().to_string() + "/.trash";
	let mut stamps: Vec<i64> = std::fs::read_dir(&trash)?
		.filter_map(|entry| entry.ok())
		.filter_map(|entry| entry.file_name().to_string_lossy().to_string().parse::<i64>().ok())
		.collect();
	stamps.sort_unstable();
	let kept_stamp = stamps.pop().unwrap();
	let backdated = (chrono::Utc::now() - chrono::Duration::hours(48)).timestamp_millis();
	std::fs::rename(format!("{trash}/{}", stamps.pop().unwrap()), format!("{trash}/{backdated}"))?;

	memories::purge_expired_trash(
		&test_storage(&root),
		chrono::Utc::now() - chrono::Duration::hours(24),
	)?;

	// the backdated set is gone (with the file), the fresh one survives and
	// its undo still works
	assert!(!std::path::Path::new(&format!("{trash}/{backdated}")).exists());
	assert!(std::path::Path::new(&format!("{trash}/{kept_stamp}")).exists());
	memories::restore_memory_file(&test_storage(&root), MemoryPath::try_new("topics/cooking.md")?)?;
	assert_eq!(read(&root, "topics/cooking.md")?.content, "kept");
	drop(dir);
	Ok(())
}
