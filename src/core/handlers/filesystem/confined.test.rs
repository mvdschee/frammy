use super::{ConfinedDir, EntryKind};
use crate::{
	core::models::filesystem::{RelativePath, SafePath},
	utils::TestDir,
};
use std::{
	fs,
	io::{Read, Write},
	os::unix::fs::{PermissionsExt, symlink},
	process::Command,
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
fn symlinks_inside_the_root_are_rejected() {
	let dir = TestDir::named("confined-fs-inside-link").unwrap();
	let root = open(&dir);
	root.create_dir_all(&rel("real")).unwrap();
	root.write(&rel("real/file.txt"), b"inside").unwrap();
	symlink("real", dir.path().join("link-dir")).unwrap();
	symlink("real/file.txt", dir.path().join("link-file")).unwrap();

	// our helper layer rejects symlinked final components and parents even
	// when the link target stays inside the root
	let err = root.read(&rel("link-file")).unwrap_err();
	assert!(err.to_string().contains("is a symlink"));
	assert!(root.open_dir(&rel("link-dir")).is_err());
	assert!(root.read(&rel("link-dir/file.txt")).is_err());
	assert!(root.symlink_metadata(&rel("link-file")).unwrap().kind() == EntryKind::Symlink);
	let entries = root.read_dir(&RelativePath::root()).unwrap();
	let link_entry = entries.iter().find(|e| e.name.as_str() == "link-file").unwrap();
	assert_eq!(link_entry.kind, EntryKind::Symlink);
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

fn mode(path: &std::path::Path) -> u32 {
	fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn parent_and_final_symlinks_are_rejected_for_every_operation() {
	let dir = TestDir::named("confined-fs-parent-link").unwrap();
	let root = open(&dir);
	root.create_dir_all(&rel("real")).unwrap();
	root.write(&rel("real/victim.txt"), b"original").unwrap();
	symlink("real", dir.path().join("link-dir")).unwrap();

	// parent-directory symlink
	assert!(root.read_bounded(&rel("link-dir/victim.txt"), 100).is_err());
	assert!(root.read_prefix(&rel("link-dir/victim.txt"), 10).is_err());
	assert!(root.write_atomic(&rel("link-dir/new.txt"), b"x").is_err());
	assert!(root.read_dir(&rel("link-dir")).is_err());
	assert!(root.open_dir(&rel("link-dir")).is_err());
	assert!(root.exists(&rel("link-dir/victim.txt")).is_err());
	assert!(root.regular_metadata(&rel("link-dir/victim.txt")).is_err());
	assert!(root.rename(&rel("link-dir/victim.txt"), &rel("moved.txt")).is_err());
	assert!(root.rename(&rel("real/victim.txt"), &rel("link-dir/moved.txt")).is_err());
	assert!(root.remove_file(&rel("link-dir/victim.txt")).is_err());
	assert!(root.remove_dir_all(&rel("link-dir")).is_err());

	// final-component symlink
	symlink("real/victim.txt", dir.path().join("final-link")).unwrap();
	let err = root.read_bounded(&rel("final-link"), 100).unwrap_err();
	assert!(err.to_string().contains("is a symlink"));
	assert!(root.write_atomic(&rel("final-link"), b"x").is_err());
	assert!(root.read_prefix(&rel("final-link"), 10).is_err());
	assert!(root.remove_file(&rel("final-link")).is_err());
	assert!(root.rename(&rel("final-link"), &rel("moved.txt")).is_err());
	assert!(root.rename(&rel("real/victim.txt"), &rel("final-link")).is_err());

	// the symlink targets were never modified and no temp files are left
	assert_eq!(fs::read(dir.path().join("real/victim.txt")).unwrap(), b"original");
	assert!(!root.exists(&rel("moved.txt")).unwrap());
	let leftover = root
		.read_dir(&RelativePath::root())
		.unwrap()
		.into_iter()
		.any(|entry| entry.name.as_str().starts_with(".frammy-tmp-"));
	assert!(!leftover);
}

#[test]
fn fifos_are_rejected_without_blocking() {
	let dir = TestDir::named("confined-fs-fifo").unwrap();
	let root = open(&dir);
	let fifo = dir.path().join("pipe");
	let status = Command::new("mkfifo").arg(&fifo).status().unwrap();
	assert!(status.success());

	let err = root.read_bounded(&rel("pipe"), 100).unwrap_err();
	assert!(err.to_string().contains("not a regular file"));
	assert!(root.read_prefix(&rel("pipe"), 10).is_err());
	assert!(root.regular_metadata(&rel("pipe")).is_err());
	assert!(root.write_atomic(&rel("pipe"), b"x").is_err());
	assert!(root.remove_file(&rel("pipe")).is_err());
	let entries = root.read_dir(&RelativePath::root()).unwrap();
	assert_eq!(
		entries.iter().find(|entry| entry.name.as_str() == "pipe").unwrap().kind,
		EntryKind::Other
	);

	// recursive removal unlinks the FIFO entry inside a tree without opening it
	root.create_dir_all(&rel("tree")).unwrap();
	let nested_fifo = dir.path().join("tree/pipe");
	assert!(Command::new("mkfifo").arg(&nested_fifo).status().unwrap().success());
	root.remove_dir_all(&rel("tree")).unwrap();
	assert!(!dir.path().join("tree").exists());
}

#[test]
fn read_capped_detects_growth_and_bounded_reads_enforce_the_cap() {
	let dir = TestDir::named("confined-fs-growth").unwrap();
	let root = open(&dir);
	root.write(&rel("grow.txt"), b"12345").unwrap();

	let mut handle = root.open_file(&rel("grow.txt")).unwrap();
	// append to the same inode after the handle was opened
	let mut append = fs::OpenOptions::new().append(true).open(dir.path().join("grow.txt")).unwrap();
	append.write_all(b"67890").unwrap();
	drop(append);
	let err = handle.read_capped(8).unwrap_err();
	assert!(err.to_string().contains("grew past"));

	root.write(&rel("nine.txt"), b"123456789").unwrap();
	assert!(root.read_bounded(&rel("nine.txt"), 8).is_err());
	assert_eq!(root.read_bounded(&rel("nine.txt"), 9).unwrap(), b"123456789");
	assert_eq!(root.read_prefix(&rel("nine.txt"), 4).unwrap(), b"1234");
}

#[test]
fn failed_atomic_write_preserves_the_old_file_and_cleans_temp_files() {
	let dir = TestDir::named("confined-fs-atomic-fail").unwrap();
	let root = open(&dir);
	root.write(&rel("keep.txt"), b"old").unwrap();

	let original = fs::metadata(dir.path()).unwrap().permissions();
	let mut read_only = original.clone();
	read_only.set_mode(0o500);
	fs::set_permissions(dir.path(), read_only).unwrap();

	// a privileged process ignores the directory mode: skip the assertion
	let mut restore = || {
		let mut perms = original.clone();
		perms.set_mode(0o700);
		let _ = fs::set_permissions(dir.path(), perms);
	};
	let probe = dir.path().join("probe");
	if fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok() {
		let _ = fs::remove_file(&probe);
		restore();
		return;
	}

	let err = root.write_atomic(&rel("keep.txt"), b"new").unwrap_err();
	assert!(err.to_string().contains("write file"));
	restore();

	assert_eq!(root.read_bounded(&rel("keep.txt"), 100).unwrap(), b"old");
	let names: Vec<String> = root
		.read_dir(&RelativePath::root())
		.unwrap()
		.into_iter()
		.map(|entry| entry.name.as_str().to_string())
		.collect();
	assert_eq!(names, vec!["keep.txt".to_string()]);
}

#[test]
fn created_and_existing_private_paths_get_private_modes() {
	let dir = TestDir::named("confined-fs-modes").unwrap();
	let root = open(&dir);
	root.create_dir_all(&rel("priv/nested")).unwrap();
	root.write(&rel("priv/nested/a.txt"), b"a").unwrap();
	root.create_new(&rel("priv/new.txt"), b"b").unwrap();

	assert_eq!(mode(&dir.path().join("priv")), 0o700);
	assert_eq!(mode(&dir.path().join("priv/nested")), 0o700);
	assert_eq!(mode(&dir.path().join("priv/nested/a.txt")), 0o600);
	assert_eq!(mode(&dir.path().join("priv/new.txt")), 0o600);

	// existing loose directories are tightened on create_dir_all and on root open
	fs::set_permissions(dir.path().join("priv"), fs::Permissions::from_mode(0o755)).unwrap();
	root.create_dir_all(&rel("priv/nested")).unwrap();
	assert_eq!(mode(&dir.path().join("priv")), 0o700);

	let loose = dir.path().join("loose");
	fs::create_dir(&loose).unwrap();
	fs::set_permissions(&loose, fs::Permissions::from_mode(0o755)).unwrap();
	let loose_safe = SafePath::new(loose.to_str().unwrap()).unwrap();
	let _tightened = ConfinedDir::open_or_create_trusted(&loose_safe).unwrap();
	assert_eq!(mode(&loose), 0o700);
}

#[test]
fn relative_paths_reject_parent_escape_and_sibling_prefixes() {
	assert!(RelativePath::try_new("../user10/secret.txt").is_err());
	assert!(RelativePath::try_new("user1/../../user10/secret.txt").is_err());
	assert_eq!(RelativePath::try_new("user1/../user1/ok.txt").unwrap().as_str(), "user1/ok.txt");

	let dir = TestDir::named("confined-fs-sibling").unwrap();
	let root = open(&dir);
	root.create_dir_all(&rel("user1")).unwrap();
	root.create_dir_all(&rel("user10")).unwrap();
	root.write(&rel("user1/ok.txt"), b"one").unwrap();
	root.write(&rel("user10/secret.txt"), b"ten").unwrap();
	assert_eq!(root.read_bounded(&rel("user1/../user1/ok.txt"), 100).unwrap(), b"one");
}
