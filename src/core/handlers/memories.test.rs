use crate::{
	Error,
	core::{
		handlers::memories,
		models::{auth::UserId, filesystem::SafePath},
	},
};
use std::path::PathBuf;

/// a unique temp dir per test, with the memories root pre-created the way
/// `memories_dir` would build it
fn temp_root(name: &str) -> Result<(PathBuf, SafePath), Error> {
	let dir =
		std::env::temp_dir().join(format!("frammy-memories-test-{}-{}", name, std::process::id()));
	let _ = std::fs::remove_dir_all(&dir);
	let root = dir.join(UserId::new().to_string()).join("memories");
	std::fs::create_dir_all(&root)?;
	let root_str = root.to_str().ok_or_else(|| Error::Config("non-utf8 temp dir".to_string()))?;
	Ok((dir, SafePath::from(root_str.to_string())))
}

#[test]
fn round_trips_a_memory_file() -> Result<(), Error> {
	let (_, root) = temp_root("roundtrip")?;

	let written =
		memories::write_memory_file(&root, "people/jane.md", "# Jane\n\nColleague [[sam]]")?;
	assert_eq!(written.path.as_str(), "people/jane.md");

	let files = memories::list_memory_files(&root)?;
	assert_eq!(files.len(), 1);
	assert_eq!(files[0].path.as_str(), "people/jane.md");
	assert!(files[0].content.contains("[[sam]]"));

	let read = memories::read_memory_file(&root, "people/jane.md")?;
	assert_eq!(read.content, written.content);

	memories::delete_memory_file(&root, "people/jane.md")?;
	assert!(memories::list_memory_files(&root)?.is_empty());
	Ok(())
}

#[test]
fn prunes_empty_directories_after_delete() -> Result<(), Error> {
	let (_, root) = temp_root("prune")?;

	memories::write_memory_file(&root, "people/jane.md", "colleague")?;
	memories::delete_memory_file(&root, "people/jane.md")?;

	// the people/ folder must be gone, not left empty
	let people = root.as_str().to_string() + "/people";
	assert!(!std::path::Path::new(&people).exists());
	Ok(())
}

#[test]
fn rejects_traversal_and_bad_paths() -> Result<(), Error> {
	let (_, root) = temp_root("reject")?;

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
	] {
		assert!(
			memories::write_memory_file(&root, bad, "x").is_err(),
			"expected {bad} to be rejected"
		);
		assert!(memories::delete_memory_file(&root, bad).is_err(), "expected {bad} to be rejected");
	}
	assert!(memories::list_memory_files(&root)?.is_empty());
	Ok(())
}

#[test]
fn accepts_the_full_taxonomy() -> Result<(), Error> {
	let (_, root) = temp_root("taxonomy")?;

	for path in [
		"profile.md",
		"people/jane.md",
		"projects/alpha.md",
		"topics/cooking/spicy.md",
		"areas/health.md",
	] {
		assert!(
			memories::write_memory_file(&root, path, "x").is_ok(),
			"expected {path} to be allowed"
		);
	}
	Ok(())
}

#[test]
fn an_absent_tree_reads_as_empty() -> Result<(), Error> {
	let (dir, _) = temp_root("absent")?;
	// a root under a different user id: never created
	let other = SafePath::from(format!("{}/nobody/memories", dir.to_str().unwrap()));
	assert!(memories::list_memory_files(&other)?.is_empty());
	Ok(())
}

#[test]
fn the_prompt_block_renders_paths_and_content() -> Result<(), Error> {
	let (_, root) = temp_root("prompt")?;

	memories::write_memory_file(&root, "people/jane.md", "The user's colleague")?;
	memories::write_memory_file(&root, "profile.md", "A short self description")?;
	let block = memories::content_block(&root, 10_000)?;

	assert!(block.contains("### people/jane.md"));
	assert!(block.contains("The user's colleague"));
	assert!(block.contains("### profile.md"));
	Ok(())
}

#[test]
fn the_prompt_block_is_empty_without_memories() -> Result<(), Error> {
	let (_, root) = temp_root("empty-prompt")?;
	assert_eq!(memories::content_block(&root, 10_000)?, "");
	Ok(())
}

#[test]
fn the_profile_block_carries_profile_md_only() -> Result<(), Error> {
	let (_, root) = temp_root("profile")?;

	// no profile yet: empty, not an error
	assert_eq!(memories::profile_block(&root, 10_000)?, "");

	memories::write_memory_file(&root, "profile.md", "Short persona notes")?;
	memories::write_memory_file(&root, "people/jane.md", "colleague")?;
	assert_eq!(memories::profile_block(&root, 10_000)?, "Short persona notes");
	Ok(())
}

#[test]
fn the_index_block_lists_paths_with_frontmatter_descriptions() -> Result<(), Error> {
	let (_, root) = temp_root("index")?;

	memories::write_memory_file(
		&root,
		"people/jane.md",
		"---\nname: \"jane\"\ndescription: \"A colleague\"\n---\n\n- notes",
	)?;
	// no frontmatter: path only
	memories::write_memory_file(&root, "topics/cooking.md", "- likes spicy food")?;

	let index = memories::index_block(&root)?;
	assert!(index.contains("- people/jane.md — A colleague"));
	assert!(index.ends_with("- topics/cooking.md"));
	Ok(())
}
