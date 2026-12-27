use super::{ConfinedDir, EntryKind};
use crate::{
	core::models::filesystem::{RelativePath, SafePath},
	utils::TestDir,
};
use std::{
	io::Read,
	os::unix::fs::{PermissionsExt, symlink},
};

fn rel(path: &str) -> RelativePath {
	RelativePath::try_new(path).unwrap()
}

fn open(dir: &TestDir) -> ConfinedDir {
	let root = dir.path_str();
	ConfinedDir::open_trusted(&SafePath::new(root.as_ref()).unwrap()).unwrap()
}

#[test]
fn handle_covers_read_write_list_rename_and_remove() {
	let dir = TestDir::named("confined-fs").unwrap();
	let root = open(&dir);

	root.create_dir_all(&rel("nested/deep")).unwrap();
	root.write(&rel("nested/deep/note.txt"), b"hello").unwrap();
	assert_eq!(root.read(&rel("nested/deep/note.txt")).unwrap(), b"hello");
	assert!(root.exists(&rel("nested/deep/note.txt")).unwrap());

	let entries = root.read_dir(&rel("nested/deep")).unwrap();
	assert_eq!(entries.len(), 1);
	assert_eq!(entries[0].name.as_str(), "note.txt");
	assert_eq!(entries[0].kind, EntryKind::File);

	let nested = root.read_dir(&rel("nested")).unwrap();
	assert_eq!(nested.len(), 1);
	assert_eq!(nested[0].name.as_str(), "deep");
	assert_eq!(nested[0].kind, EntryKind::Dir);

	root.rename(&rel("nested/deep/note.txt"), &rel("nested/deep/renamed.txt")).unwrap();
	assert!(!root.exists(&rel("nested/deep/note.txt")).unwrap());
	assert_eq!(root.read(&rel("nested/deep/renamed.txt")).unwrap(), b"hello");

	let metadata = root.metadata(&rel("nested/deep/renamed.txt")).unwrap();
	assert_eq!(metadata.len(), 5);
	assert!(metadata.is_file());
	assert_eq!(metadata.kind(), EntryKind::File);
	assert!(root.symlink_metadata(&rel("nested/deep/renamed.txt")).unwrap().is_file());
	assert!(metadata.modified().unwrap() <= chrono::Utc::now());

	root.remove_file(&rel("nested/deep/renamed.txt")).unwrap();
	assert!(!root.exists(&rel("nested/deep/renamed.txt")).unwrap());
	root.remove_dir_all(&rel("nested")).unwrap();
	assert!(!root.exists(&rel("nested")).unwrap());
}

#[test]
fn empty_relative_path_refers_to_the_open_directory() {
	let dir = TestDir::named("confined-fs-empty").unwrap();
	let root = open(&dir);
	root.write(&rel("file.txt"), b"x").unwrap();

	let metadata = root.metadata(&RelativePath::root()).unwrap();
	assert!(metadata.is_dir());
	assert_eq!(metadata.kind(), EntryKind::Dir);
	assert!(root.exists(&RelativePath::root()).unwrap());
	assert!(root.create_dir_all(&RelativePath::root()).is_ok());

	let entries = root.read_dir(&RelativePath::root()).unwrap();
	assert_eq!(entries.len(), 1);
	assert_eq!(entries[0].name.as_str(), "file.txt");

	let same = root.open_dir(&RelativePath::root()).unwrap();
	assert!(same.exists(&rel("file.txt")).unwrap());
	assert!(root.open_file(&RelativePath::root()).is_err());
	assert!(root.remove_dir_all(&RelativePath::root()).is_err());
}

#[test]
fn open_file_metadata_comes_from_the_handle() {
	let dir = TestDir::named("confined-fs-handle").unwrap();
	let root = open(&dir);
	root.write(&rel("file.txt"), b"12345").unwrap();

	let mut file = root.open_file(&rel("file.txt")).unwrap();
	assert_eq!(file.metadata().unwrap().len(), 5);

	root.rename(&rel("file.txt"), &rel("moved.txt")).unwrap();
	assert_eq!(file.metadata().unwrap().len(), 5);

	let mut bytes = Vec::new();
	file.read_to_end(&mut bytes).unwrap();
	assert_eq!(bytes, b"12345");

	root.remove_file(&rel("moved.txt")).unwrap();
	assert_eq!(file.metadata().unwrap().len(), 5);
}

#[test]
fn created_directories_and_files_are_private() {
	let dir = TestDir::named("confined-fs-perms").unwrap();
	let root = open(&dir);
	root.create_dir_all(&rel("private/nested")).unwrap();
	root.write(&rel("private/nested/file.txt"), b"secret").unwrap();

	let mode =
		|path: &str| std::fs::metadata(dir.path().join(path)).unwrap().permissions().mode() & 0o777;
	assert_eq!(mode("private"), 0o700);
	assert_eq!(mode("private/nested"), 0o700);
	assert_eq!(mode("private/nested/file.txt"), 0o600);
}

#[test]
fn symlinks_outside_the_root_are_blocked() {
	let dir = TestDir::named("confined-fs-escape").unwrap();
	let outside = TestDir::named("confined-fs-outside").unwrap();
	std::fs::write(outside.path().join("secret.txt"), b"outside secret").unwrap();

	let root = open(&dir);
	symlink(outside.path().join("secret.txt"), dir.path().join("escape-file")).unwrap();
	symlink(outside.path(), dir.path().join("escape-dir")).unwrap();

	assert!(root.read(&rel("escape-file")).is_err());
	assert!(root.metadata(&rel("escape-file")).is_err());
	assert!(root.open_dir(&rel("escape-dir")).is_err());
	assert!(root.read(&rel("escape-dir/secret.txt")).is_err());

	assert_eq!(root.symlink_metadata(&rel("escape-file")).unwrap().kind(), EntryKind::Symlink);

	let entries = root.read_dir(&RelativePath::root()).unwrap();
	let escape_entry = entries.iter().find(|e| e.name.as_str() == "escape-file").unwrap();
	assert_eq!(escape_entry.kind, EntryKind::Symlink);
}

#[test]
fn symlinks_inside_the_root_are_followed_but_reported() {
	let dir = TestDir::named("confined-fs-inside-link").unwrap();
	let root = open(&dir);
	root.create_dir_all(&rel("real")).unwrap();
	root.write(&rel("real/file.txt"), b"inside").unwrap();
	symlink("real", dir.path().join("link-dir")).unwrap();
	symlink("real/file.txt", dir.path().join("link-file")).unwrap();

	assert_eq!(root.read(&rel("link-file")).unwrap(), b"inside");
	assert!(root.open_dir(&rel("link-dir")).unwrap().exists(&rel("file.txt")).unwrap());
	assert_eq!(root.symlink_metadata(&rel("link-file")).unwrap().kind(), EntryKind::Symlink);
	assert_eq!(root.metadata(&rel("link-file")).unwrap().kind(), EntryKind::File);
}

#[cfg(target_os = "linux")]
#[test]
fn non_utf8_entry_names_are_skipped() {
	use std::os::unix::ffi::OsStringExt;

	let dir = TestDir::named("confined-fs-nonutf8").unwrap();
	let root = open(&dir);
	root.write(&rel("ok.txt"), b"ok").unwrap();
	let bad = std::ffi::OsString::from_vec(vec![b'b', 0xff]);
	std::fs::write(dir.path().join(&bad), b"bad").unwrap();

	let names: Vec<String> = root
		.read_dir(&RelativePath::root())
		.unwrap()
		.into_iter()
		.map(|entry| entry.name.as_str().to_string())
		.collect();
	assert_eq!(names, vec!["ok.txt".to_string()]);
}

#[test]
fn open_trusted_requires_an_absolute_root() {
	let relative = SafePath::new("test-tmp/relative-root").unwrap();
	assert!(ConfinedDir::open_trusted(&relative).is_err());
}
