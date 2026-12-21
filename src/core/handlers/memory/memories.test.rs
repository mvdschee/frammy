use crate::{
	Error,
	core::{
		handlers::memory::memories,
		models::{
			auth::UserId,
			filesystem::SafePath,
			memory::memories::{ImportedFile, MemoryContent, MemoryFile, MemoryPath},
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

fn write(root: &SafePath, path: &str, content: &str) -> Result<MemoryFile, Error> {
	let path = MemoryPath::try_new(path)?;
	let content = MemoryContent::try_new(content)?;
	memories::write_memory_file(root, path, content)
}

fn read(root: &SafePath, path: &str) -> Result<MemoryFile, Error> {
	memories::read_memory_file(root, MemoryPath::try_new(path)?)
}

fn delete(root: &SafePath, path: &str) -> Result<(), Error> {
	memories::delete_memory_file(root, MemoryPath::try_new(path)?)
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
fn the_index_block_lists_paths_with_frontmatter_descriptions() -> Result<(), Error> {
	let (_dir, root) = temp_root("index")?;

	write(
		&root,
		"people/jane.md",
		"---\nname: \"jane\"\ndescription: \"A colleague\"\n---\n\n- notes",
	)?;
	// no frontmatter: path only
	write(&root, "topics/cooking.md", "- likes spicy food")?;

	let index = memories::index_block(&root)?;
	assert!(index.contains("- people/jane.md — A colleague"));
	assert!(index.ends_with("- topics/cooking.md"));
	Ok(())
}

// --- import ---

fn imported(path: &str, content: &str) -> ImportedFile {
	ImportedFile {
		path: path.to_string(),
		content: content.to_string(),
	}
}

#[test]
fn import_maps_foreign_paths_into_the_taxonomy() -> Result<(), Error> {
	let (_dir, root) = temp_root("import-map")?;

	let report = memories::import_memory_files(
		&root,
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
		&root,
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

	let mut files = Vec::new();
	for i in 0..(memories::MAX_FILES + 10) {
		files.push(imported(&format!("bulk{i}.md"), &format!("- note {i}")));
	}
	let report = memories::import_memory_files(&root, &files)?;
	assert_eq!(report.imported.len(), memories::MAX_FILES);
	assert_eq!(report.skipped.len(), 10);

	// the per-file cap: one oversized file is skipped, the rest land (a
	// fresh tree, so the file-count cap is out of the picture)
	let (_dir, fresh) = temp_root("import-file-cap")?;
	let mut sizes = vec![imported("big.md", &"x".repeat(memories::FILE_MAX_BYTES + 1))];
	sizes.push(imported("small.md", "fits"));
	let report = memories::import_memory_files(&fresh, &sizes)?;
	assert_eq!(report.imported.len(), 1);
	assert_eq!(report.imported[0].path.as_str(), "topics/small.md");
	assert_eq!(report.skipped[0].path, "big.md");
	Ok(())
}

#[test]
fn import_overwrites_existing_paths_without_duplicates() -> Result<(), Error> {
	let (_dir, root) = temp_root("import-overwrite")?;

	write(&root, "people/jane.md", "old content")?;
	let report =
		memories::import_memory_files(&root, &[imported("people/jane.md", "new content")])?;

	assert_eq!(report.imported.len(), 1);
	let files = memories::list_memory_files(&root)?;
	assert_eq!(files.len(), 1);
	assert_eq!(files[0].content, "new content");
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
