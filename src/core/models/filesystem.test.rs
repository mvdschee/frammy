use super::ConfigPath;
use crate::{Error, core::handlers::filesystem::validate_relative};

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
