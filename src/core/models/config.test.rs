use super::{DataDir, StoreDbPath, StoreKeyPath};
use crate::{
	Error,
	core::{
		handlers::filesystem::validate_relative,
		models::filesystem::{RelativePath, SafePath},
	},
};

#[test]
fn store_paths_are_single_files_inside_the_data_dir() -> crate::Result<()> {
	let dir = DataDir::try_new("/data")?;
	let db = StoreDbPath::try_new(&dir, &validate_relative("store.db")?)?;
	let db: &SafePath = db.as_ref();
	assert_eq!(db.as_str(), "/data/store.db");

	let key = StoreKeyPath::try_new(&dir, &validate_relative("store.key")?)?;
	let key: &SafePath = key.as_ref();
	assert_eq!(key.as_str(), "/data/store.key");
	Ok(())
}

#[test]
fn store_paths_reject_nested_or_empty_names() {
	let dir = DataDir::try_new("/data").unwrap();
	assert!(matches!(
		StoreDbPath::try_new(&dir, &validate_relative("nested/store.db").unwrap()),
		Err(Error::Config(_))
	));
	assert!(matches!(StoreKeyPath::try_new(&dir, &RelativePath::root()), Err(Error::Config(_))));
}
