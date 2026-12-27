use super::ensure_keyfile;
use crate::{core::models::filesystem::SafePath, utils::TestDir};
use std::{
	fs,
	os::unix::fs::{PermissionsExt, symlink},
};

fn path_in(dir: &TestDir, name: &str) -> SafePath {
	SafePath::new(&format!("{}/{name}", dir.path_str())).unwrap()
}

fn mode(path: &SafePath) -> u32 {
	fs::metadata(path.as_str()).unwrap().permissions().mode() & 0o777
}

#[test]
fn creates_private_keyfile_and_tightens_existing_permissions() -> crate::Result<()> {
	let dir = TestDir::named("frammy-cipher-perms")?;
	let path = path_in(&dir, "store.key");

	let key = ensure_keyfile(&path)?;
	assert_eq!(key.len(), 64);
	assert_eq!(fs::read_to_string(path.as_str())?, key);
	assert_eq!(mode(&path), 0o600);

	fs::set_permissions(path.as_str(), fs::Permissions::from_mode(0o644))?;
	let again = ensure_keyfile(&path)?;
	assert_eq!(again, key);
	assert_eq!(mode(&path), 0o600);
	Ok(())
}

#[test]
fn symlinked_keyfile_is_rejected() -> crate::Result<()> {
	let dir = TestDir::named("frammy-cipher-symlink")?;
	let target = path_in(&dir, "target.key");
	fs::write(target.as_str(), "0".repeat(64))?;
	let link = path_in(&dir, "store.key");
	symlink(target.as_str(), link.as_str())?;

	let err = ensure_keyfile(&link).unwrap_err();
	assert!(err.to_string().contains("is a symlink"));
	// the symlink and target are left untouched
	assert_eq!(fs::read_to_string(target.as_str())?, "0".repeat(64));
	Ok(())
}

#[test]
fn oversized_keyfile_is_rejected_by_the_bounded_read() -> crate::Result<()> {
	let dir = TestDir::named("frammy-cipher-oversize")?;
	let path = path_in(&dir, "store.key");
	let mut content = "0".repeat(64);
	content.push_str(&"x".repeat(200));
	fs::write(path.as_str(), content)?;

	let err = ensure_keyfile(&path).unwrap_err();
	assert!(err.to_string().contains("byte limit"), "{err}");
	Ok(())
}
