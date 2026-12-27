use super::{ArtifactPath, ConfigPath, ConversationPath, ProjectPath, RelativePath, SafePath};
use crate::{
	Error,
	core::handlers::filesystem::{safe_path, validate_relative},
};

#[test]
fn absolute_config_paths_are_preserved_and_normalized() {
	assert_eq!(ConfigPath::try_new("/data").unwrap().as_str(), "/data");
	assert_eq!(
		ConfigPath::try_new("  /data/./models/../uploads/ ").unwrap().as_str(),
		"/data/uploads"
	);
	assert_eq!(ConfigPath::try_new("//data/").unwrap().as_str(), "/data");
}

#[test]
fn relative_config_paths_resolve_against_the_working_directory() {
	let cwd = std::env::current_dir().unwrap();
	let expected = cwd.join("data");
	assert_eq!(ConfigPath::try_new("data").unwrap().as_str(), expected.to_str().unwrap());
	assert_eq!(ConfigPath::try_new("./data/").unwrap().as_str(), expected.to_str().unwrap());

	let parent_expected = cwd.parent().unwrap().join("shared-data");
	assert_eq!(
		ConfigPath::try_new("../shared-data").unwrap().as_str(),
		parent_expected.to_str().unwrap()
	);
}

#[test]
fn empty_config_paths_are_rejected() {
	assert!(matches!(ConfigPath::try_new(""), Err(Error::Config(_))));
	assert!(matches!(ConfigPath::try_new("   "), Err(Error::Config(_))));
}

#[test]
fn config_paths_and_relative_paths_read_leading_slashes_differently() {
	assert_eq!(ConfigPath::try_new("/data").unwrap().as_str(), "/data");
	assert_eq!(validate_relative("/data").unwrap().as_str(), "data");
}

#[test]
fn join_relative_builds_a_child_under_the_config_path() -> crate::Result<()> {
	let base = ConfigPath::try_new("/data")?;
	let child = base.join_relative(&validate_relative("store.db")?)?;
	assert_eq!(child.as_str(), "/data/store.db");

	let nested = base.join_relative(&validate_relative("nested/store.db")?)?;
	assert_eq!(nested.as_str(), "/data/nested/store.db");
	Ok(())
}

#[test]
fn safe_path_joins_children_inside_the_base() -> crate::Result<()> {
	assert_eq!(safe_path("/data/user1", "notes/a.md")?.as_str(), "/data/user1/notes/a.md");
	assert_eq!(safe_path("/data/user1", "")?.as_str(), "/data/user1");
	assert_eq!(safe_path("/data/user1", ".")?.as_str(), "/data/user1");
	assert_eq!(safe_path("/data/user1", "notes/../a.md")?.as_str(), "/data/user1/a.md");
	// a leading slash means relative to the base, not absolute
	assert_eq!(safe_path("/data/user1", "/notes/a.md")?.as_str(), "/data/user1/notes/a.md");
	assert_eq!(safe_path("data/user1", "notes/a.md")?.as_str(), "data/user1/notes/a.md");
	Ok(())
}

#[test]
fn safe_path_rejects_traversal_out_of_the_base() {
	assert!(matches!(safe_path("/data/user1", "../user2/file"), Err(Error::FileSystem(_))));
	assert!(matches!(safe_path("/data/user1", ".."), Err(Error::FileSystem(_))));
	assert!(matches!(safe_path("/data/user1", "../../etc/passwd"), Err(Error::FileSystem(_))));
	assert!(matches!(safe_path("data/user1", "../user2/file"), Err(Error::FileSystem(_))));
}

#[test]
fn safe_path_containment_is_component_aware() {
	// a sibling with a shared string prefix is not inside the base
	assert!(matches!(safe_path("/data/user1", "../user10/file"), Err(Error::FileSystem(_))));
	assert!(matches!(safe_path("/data/user1", "../user1-archive/file"), Err(Error::FileSystem(_))));
	assert_eq!(
		safe_path("/data/user1", "../user1/notes.md").unwrap().as_str(),
		"/data/user1/notes.md"
	);
}

#[test]
fn relative_path_validation_lives_in_its_constructor() -> crate::Result<()> {
	assert_eq!(RelativePath::try_new("/data")?.as_str(), "data");
	assert_eq!(RelativePath::try_new("a/./b")?.as_str(), "a/b");
	assert_eq!(RelativePath::root().as_str(), "");
	assert!(matches!(RelativePath::try_new("../escape"), Err(Error::FileSystem(_))));
	Ok(())
}

#[test]
fn absolute_folder_wrappers_reject_relative_paths() {
	let relative = SafePath::new("relative/path").unwrap();
	assert!(matches!(ConversationPath::try_new(relative.clone()), Err(Error::FileSystem(_))));
	assert!(matches!(ArtifactPath::try_new(relative.clone()), Err(Error::FileSystem(_))));
	assert!(matches!(ProjectPath::try_new(relative), Err(Error::FileSystem(_))));
}
