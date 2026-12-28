use crate::{
	Error, Result,
	config::FILE_PERMISSION,
	core::{
		handlers::{
			filesystem::{self, ConfinedDir, EntryKind},
			storage::UserStorage,
		},
		models::{
			auth::UserId,
			config::DataDir,
			filesystem::{RelativePath, SafePath},
			memory::memories::{
				FILE_MAX_BYTES, FOLDERS, IMPORT_MAX_FILES, ImportReport, ImportSkipped,
				ImportedFile, MAX_DEPTH, MAX_FILES, MemoryContent, MemoryFile, MemoryPath,
				TOTAL_MAX_BYTES, TrashedMemory,
			},
		},
	},
};
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::io::Write as _;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// How much of `profile.md` one chat system prompt carries. The profile is
/// the only full content always in context; everything else is on demand.
pub const PROFILE_MAX_CHARS: usize = 4 * 1024;

/// Where one account's memories live on disk:
/// `{data_dir}/{user_id}/memories/`.
pub fn memories_dir(data_dir: &DataDir, user_id: UserId) -> Result<SafePath> {
	filesystem::safe_path(data_dir.as_str(), &format!("{user_id}/memories"))
}

/// Inside the memory root: the trash subdirectory deleted files move to, so
/// every delete (manual and the agent's `delete_memory` tool) is undoable.
/// The walk skips dot entries, so trash never shows in listings or prompts.
pub const TRASH_DIR_NAME: &str = ".trash";

/// Trash entry layout: `{root}/.trash/{moved_at_millis}/{original path}` —
/// the top-level name doubles as the purge timestamp, the inside keeps the
/// original relative path so a restore can move the file back verbatim.
fn trash_entry_relative(stamp: i64, path: &MemoryPath) -> Result<RelativePath> {
	RelativePath::try_new(&format!("{TRASH_DIR_NAME}/{stamp}/{}", path.as_str()))
}

/// The memories directory name under the account storage root.
const MEMORIES_DIR_NAME: &str = "memories";

fn memory_root_relative() -> Result<RelativePath> {
	RelativePath::try_new(MEMORIES_DIR_NAME)
}

fn memory_relative(path: &MemoryPath) -> Result<RelativePath> {
	RelativePath::try_new(path.as_str())
}

/// Metadata-only view of the memory tree: every valid `.md` file's size and
/// the aggregate bytes. No file content is read, so the accounting cannot be
/// truncated by the listing's response caps.
struct MemoryTreeUsage {
	files: HashMap<String, usize>,
	total_bytes: usize,
}

fn scan_memory_usage(dir: &ConfinedDir, memory_root: &RelativePath) -> Result<MemoryTreeUsage> {
	let mut usage = MemoryTreeUsage {
		files: HashMap::new(),
		total_bytes: 0,
	};
	if !dir.exists(memory_root)? {
		return Ok(usage);
	}
	let root_dir = dir.open_dir(memory_root)?;
	collect_memory_metadata(&root_dir, "", 0, &mut usage)?;
	Ok(usage)
}

fn collect_memory_metadata(
	dir: &ConfinedDir,
	prefix: &str,
	depth: usize,
	usage: &mut MemoryTreeUsage,
) -> Result<()> {
	if depth > MAX_DEPTH {
		return Ok(());
	}
	for entry in dir.entries()? {
		let name = entry.name.as_str();
		if name.starts_with('.') {
			continue;
		}
		let relative = if prefix.is_empty() {
			name.to_string()
		} else {
			format!("{prefix}/{name}")
		};
		match entry.kind {
			EntryKind::Dir => {
				let child = dir.open_dir(&entry.name)?;
				collect_memory_metadata(&child, &relative, depth + 1, usage)?;
			},
			EntryKind::File if name.ends_with(".md") => {
				if MemoryPath::try_new(&relative).is_ok() {
					let len = usize::try_from(entry.len).unwrap_or(usize::MAX);
					usage.total_bytes = usage.total_bytes.saturating_add(len);
					usage.files.insert(relative, len);
				}
			},
			EntryKind::Symlink | EntryKind::Other | EntryKind::File => {},
		}
	}
	Ok(())
}

/// All memory files under `root`, sorted by path. Dot files and symlinks
/// are skipped (the same escape-hatch rule the workspace file route
/// applies); the walk stops at the caps so a huge tree cannot flood the
/// response or the prompt.
pub fn list_memory_files(root: &SafePath) -> Result<Vec<MemoryFile>> {
	let Some(root_dir) = ConfinedDir::try_open_trusted(root)? else {
		return Ok(Vec::new());
	};
	list_memory_files_in(&root_dir)
}

fn list_memory_files_in(root_dir: &ConfinedDir) -> Result<Vec<MemoryFile>> {
	let mut files = Vec::new();
	let mut total_bytes = 0usize;
	walk(root_dir, "", 0, &mut files, &mut total_bytes)?;
	files.sort_by(|a, b| a.path.cmp(&b.path));
	Ok(files)
}

fn walk(
	dir: &ConfinedDir,
	prefix: &str,
	depth: usize,
	files: &mut Vec<MemoryFile>,
	total_bytes: &mut usize,
) -> Result<()> {
	if depth > MAX_DEPTH || files.len() >= MAX_FILES || *total_bytes >= TOTAL_MAX_BYTES {
		return Ok(());
	}

	for entry in dir.read_dir(&RelativePath::root())? {
		let name = entry.name.as_str();
		if name.starts_with('.') {
			continue;
		}
		let relative = if prefix.is_empty() {
			name.to_string()
		} else {
			format!("{prefix}/{name}")
		};

		match entry.kind {
			EntryKind::Dir => {
				let child = dir.open_dir(&entry.name)?;
				walk(&child, &relative, depth + 1, files, total_bytes)?;
			},
			EntryKind::File if name.ends_with(".md") => {
				if files.len() >= MAX_FILES || *total_bytes >= TOTAL_MAX_BYTES {
					return Ok(());
				}
				// a file on disk that no longer validates (e.g. dropped in
				// manually, off-taxonomy) is skipped, not a whole-listing failure
				let Ok(path) = MemoryPath::try_new(&relative) else {
					continue;
				};
				let bytes = dir.read_bounded(&entry.name, FILE_MAX_BYTES as u64)?;
				let content = String::from_utf8(bytes)
					.map_err(|_| Error::FileSystem(format!("{relative} is not UTF-8")))?;
				*total_bytes += content.len();
				files.push(MemoryFile {
					path,
					updated_at: dir.modified(&entry.name)?,
					content,
				});
			},
			EntryKind::Symlink | EntryKind::Other => {},
			EntryKind::File => {},
		}
	}

	Ok(())
}

/// One memory file's content, by its validated path.
pub fn read_memory_file(root: &SafePath, path: MemoryPath) -> Result<MemoryFile> {
	let Some(root_dir) = ConfinedDir::try_open_trusted(root)? else {
		return Err(Error::NotFound("memory not found".to_string()));
	};
	let relative = memory_relative(&path)?;

	// existence first, so a missing file is a normal not-found rather than
	// a filesystem error from the read
	if !root_dir.exists(&relative)? {
		return Err(Error::NotFound("memory not found".to_string()));
	}
	let bytes = root_dir.read_bounded(&relative, FILE_MAX_BYTES as u64)?;
	let content = String::from_utf8(bytes)
		.map_err(|_| Error::FileSystem(format!("{} is not UTF-8", relative.as_str())))?;
	Ok(MemoryFile {
		path,
		updated_at: root_dir.modified(&relative)?,
		content,
	})
}

/// Creates or overwrites one memory file under the account's memory tree,
/// enforcing the tree caps and the account storage quota under the shared
/// per-user storage lock. The path and content arrive validated (`MemoryPath`
/// / `MemoryContent`); parent directories are created on demand.
pub fn write_memory_file(
	storage: &UserStorage,
	path: MemoryPath,
	content: MemoryContent,
) -> Result<MemoryFile> {
	let memory_root = memory_root_relative()?;
	let relative = memory_root.join(&memory_relative(&path)?)?;
	let bytes = content.as_str().as_bytes();

	storage.with_lock(|guard| {
		let usage = scan_memory_usage(guard.dir(), &memory_root)?;
		let exists = usage.files.contains_key(path.as_str());
		let old_size = usage.files.get(path.as_str()).copied().unwrap_or(0);
		if !exists && usage.files.len() >= MAX_FILES {
			return Err(Error::Chat(format!("at most {MAX_FILES} memory files")));
		}
		let new_total = usage
			.total_bytes
			.checked_sub(old_size)
			.and_then(|value| value.checked_add(bytes.len()))
			.ok_or_else(|| {
				Error::Chat(format!("memories together must not exceed {TOTAL_MAX_BYTES} bytes"))
			})?;
		if new_total > TOTAL_MAX_BYTES {
			return Err(Error::Chat(format!(
				"memories together must not exceed {TOTAL_MAX_BYTES} bytes"
			)));
		}

		guard.write_file(&relative, bytes)?;

		Ok(MemoryFile {
			path,
			updated_at: Utc::now(),
			content: content.as_str().to_string(),
		})
	})
}

/// Moves one memory file into the trash, then prunes the directory it sat
/// in if that directory is now empty (the tree stays tidy without empty
/// folders). The move is a rename within the root, so a delete stays
/// undoable and agent-initiated deletes get the same safety.
pub fn delete_memory_file(storage: &UserStorage, path: MemoryPath) -> Result<()> {
	let memory_root = memory_root_relative()?;
	let relative = memory_relative(&path)?;
	let full = memory_root.join(&relative)?;
	storage.with_lock(|guard| {
		let dir = guard.dir();
		if dir.regular_metadata(&full).is_err() {
			return Err(Error::NotFound("memory not found".to_string()));
		}

		let entry = trash_entry_relative(Utc::now().timestamp_millis(), &path)?;
		let entry_full = memory_root.join(&entry)?;
		guard.move_file_creating_parents(&full, &entry_full)?;

		if let Some(parent) = relative.parent()
			&& !parent.as_str().is_empty()
		{
			let parent_full = memory_root.join(&parent)?;
			let _ = guard.delete_empty_dir(&parent_full);
		}
		Ok(())
	})
}

/// Copies the newest trash copy of `path` back to its original place without
/// ever replacing a live file. The destination is created with `create_new`,
/// the copied bytes are verified from metadata, and only then is the trash
/// source removed. A live file at that path blocks the restore; the trash
/// copy stays, so the caller can free the path and try again.
pub fn restore_memory_file(storage: &UserStorage, path: MemoryPath) -> Result<()> {
	let memory_root = memory_root_relative()?;
	let relative = memory_relative(&path)?;
	let live_full = memory_root.join(&relative)?;
	storage.with_lock(|guard| {
		let dir = guard.dir().try_clone()?;
		if !dir.exists(&memory_root)? {
			return Err(Error::NotFound("memory not found".to_string()));
		}
		let memory_dir = dir.open_dir(&memory_root)?;
		if dir.exists(&live_full)? {
			return Err(Error::Chat("a memory file already exists at this path".to_string()));
		}

		let entry = newest_trash_entry(&memory_dir, &path)?
			.ok_or_else(|| Error::NotFound("memory not found".to_string()))?;
		let bytes = memory_dir.read_bounded(&entry, FILE_MAX_BYTES as u64)?;

		// create_new refuses an existing live path and creates missing parents
		// while charging the account storage quota under the same lock.
		guard.create_file_new(&live_full, &bytes)?;
		let written = dir.regular_metadata(&live_full)?;
		if written.len() != bytes.len() as u64 {
			return Err(Error::FileSystem(
				"restored memory size did not match the trash copy".to_string(),
			));
		}
		let source_full = memory_root.join(&entry)?;
		guard.delete_file(&source_full)?;

		if let Some(parent) = entry.parent() {
			let parent_full = memory_root.join(&parent)?;
			let _ = guard.delete_empty_dir(&parent_full);
		}
		Ok(())
	})
}

/// The trash copy of `path` in the newest timestamp directory that holds one.
/// A missing trash directory (nothing deleted yet) reads as none found.
fn newest_trash_entry(root_dir: &ConfinedDir, path: &MemoryPath) -> Result<Option<RelativePath>> {
	let trash = RelativePath::try_new(TRASH_DIR_NAME)?;
	let mut stamps = match root_dir.read_dir(&trash) {
		Ok(entries) => entries
			.into_iter()
			.filter_map(|entry| entry.name.as_str().parse::<i64>().ok())
			.collect::<Vec<i64>>(),
		Err(_) => return Ok(None),
	};
	stamps.sort_unstable();
	stamps.dedup();
	stamps.reverse();

	for stamp in stamps {
		let entry = trash_entry_relative(stamp, path)?;
		if root_dir.exists(&entry)? {
			return Ok(Some(entry));
		}
	}
	Ok(None)
}

/// Removes trash timestamp directories older than `cutoff` (whole-directory
/// removal, names are the moved-at timestamps). A missing trash directory is
/// the normal nothing-to-purge case.
pub fn purge_expired_trash(storage: &UserStorage, cutoff: DateTime<Utc>) -> Result<()> {
	let memory_root = memory_root_relative()?;
	storage.with_lock(|guard| {
		let dir = guard.dir().try_clone()?;
		if !dir.exists(&memory_root)? {
			return Ok(());
		}
		let memory_dir = dir.open_dir(&memory_root)?;
		let trash = RelativePath::try_new(TRASH_DIR_NAME)?;
		let entries = match memory_dir.read_dir(&trash) {
			Ok(entries) => entries,
			Err(_) => return Ok(()),
		};
		let mut expired = Vec::new();
		for entry in entries {
			let Ok(stamp) = entry.name.as_str().parse::<i64>() else {
				continue;
			};
			if entry.kind != EntryKind::Dir {
				continue;
			}
			if DateTime::from_timestamp_millis(stamp).is_some_and(|at| at < cutoff) {
				let rel = RelativePath::try_new(&format!("{TRASH_DIR_NAME}/{stamp}"))?;
				expired.push(memory_root.join(&rel)?);
			}
		}
		for rel in expired {
			guard
				.delete_dir_tree(&rel)
				.map_err(|e| Error::FileSystem(format!("Failed to purge {}: {e}", rel.as_str())))?;
		}
		Ok(())
	})
}

/// The trash's contents for the settings' "recently deleted" section: one
/// row per unique file path with the newest time it was deleted, newest
/// first. Files inside are only ever what our own delete moved there, but a
/// relative path that no longer validates (tampered with by hand) is
/// skipped, not a whole-list failure.
pub fn list_trash(root: &SafePath) -> Result<Vec<TrashedMemory>> {
	let Some(root_dir) = ConfinedDir::try_open_trusted(root)? else {
		return Ok(vec![]);
	};
	let trash = RelativePath::try_new(TRASH_DIR_NAME)?;
	let mut stamps = match root_dir.read_dir(&trash) {
		Ok(entries) => entries
			.into_iter()
			.filter_map(|entry| entry.name.as_str().parse::<i64>().ok())
			.collect::<Vec<i64>>(),
		Err(_) => return Ok(vec![]),
	};
	// newest first, so the seen-check below keeps the newest delete per path
	stamps.sort_unstable();
	stamps.reverse();

	let mut seen = std::collections::HashSet::new();
	let mut files = Vec::new();
	for stamp in stamps {
		let Some(deleted_at) = DateTime::from_timestamp_millis(stamp) else {
			continue;
		};
		let stamp_rel = RelativePath::try_new(&format!("{TRASH_DIR_NAME}/{stamp}"))?;
		let Ok(stamp_dir) = root_dir.open_dir(&stamp_rel) else {
			continue;
		};
		collect_trash_files(&stamp_dir, "", 0, deleted_at, &mut files)?;
	}

	let mut listed = Vec::new();
	for (relative, deleted_at) in files {
		if !seen.insert(relative.clone()) {
			continue;
		}
		if let Ok(path) = MemoryPath::try_new(&relative) {
			listed.push(TrashedMemory {
				path,
				deleted_at,
			});
		}
	}
	listed.sort_by_key(|file| std::cmp::Reverse(file.deleted_at));
	Ok(listed)
}

/// Recursively lists the regular files under one trash timestamp directory,
/// as `(relative path, moved-at)` pairs. Depth-bounded like the memory walk.
fn collect_trash_files(
	dir: &ConfinedDir,
	prefix: &str,
	depth: usize,
	deleted_at: DateTime<Utc>,
	files: &mut Vec<(String, DateTime<Utc>)>,
) -> Result<()> {
	if depth > MAX_DEPTH || files.len() >= MAX_FILES {
		return Ok(());
	}
	let entries = match dir.read_dir(&RelativePath::root()) {
		Ok(entries) => entries,
		Err(_) => return Ok(()),
	};

	for entry in entries {
		let name = entry.name.as_str();
		let relative = if prefix.is_empty() {
			name.to_string()
		} else {
			format!("{prefix}/{name}")
		};

		match entry.kind {
			EntryKind::Dir => {
				let child = dir.open_dir(&entry.name)?;
				collect_trash_files(&child, &relative, depth + 1, deleted_at, files)?;
			},
			EntryKind::File if name.ends_with(".md") => {
				files.push((relative, deleted_at));
			},
			EntryKind::Symlink | EntryKind::Other | EntryKind::File => {},
		}
	}
	Ok(())
}

/// Maps an import's client-side path into the tree's taxonomy. Paths from a
/// foreign export rarely follow the tree's rules, so: `profile.md` (any case)
/// stays put, a first folder matching the taxonomy is kept (lowercased),
/// everything else lands under `topics/` as `topics/<filename>`. Dot segments
/// are treated as junk from the source tree, not as hidden files. `None` for
/// anything that would still not validate (non-`.md`, over-deep).
fn map_import_path(raw: &str) -> Option<MemoryPath> {
	let normalized = raw.replace('\\', "/");
	let trimmed = normalized.trim_matches('/');
	if trimmed.is_empty() {
		return None;
	}

	let mut parts: Vec<String> = trimmed
		.split('/')
		.filter(|part| !part.is_empty() && !part.starts_with('.'))
		.map(str::to_string)
		.collect();
	if parts.is_empty() {
		return None;
	}

	let first = parts[0].to_ascii_lowercase();
	let mapped = if parts.len() == 1 && first == "profile.md" {
		first
	} else if FOLDERS.contains(&first.as_str()) {
		parts[0] = first;
		parts.join("/")
	} else {
		// an unknown top folder collapses under topics/ with only the file
		// name kept: the depth bound does not allow a nested group folder
		format!("topics/{}", parts.last().unwrap())
	};

	MemoryPath::try_new(&mapped).ok()
}

/// Bulk import: maps each offered file into the taxonomy, deduplicates
/// destinations (the last entry wins), then writes what fits. The batch count,
/// per-file content cap and aggregate bytes were validated at payload
/// construction; the importer re-checks count/aggregate for direct callers
/// before any write. Final-tree limits are checked per destination against
/// metadata accounting (`old_total - old_size + new_size`), so overwrites are
/// charged only their growth and duplicates are not double-counted. An
/// unusable path or final-tree cap violation skips that one file (reported,
/// not fatal); a filesystem/quota error aborts the whole batch.
pub fn import_memory_files(storage: &UserStorage, files: &[ImportedFile]) -> Result<ImportReport> {
	if files.len() > IMPORT_MAX_FILES {
		return Err(Error::Chat(format!(
			"at most {IMPORT_MAX_FILES} memory files may be imported at once"
		)));
	}
	let mut incoming_total = 0usize;
	for file in files {
		incoming_total = incoming_total
			.checked_add(file.content().as_str().len())
			.ok_or_else(|| Error::Chat("import content is too large".to_string()))?;
	}
	if incoming_total > TOTAL_MAX_BYTES {
		return Err(Error::Chat(format!("import content must not exceed {TOTAL_MAX_BYTES} bytes")));
	}

	let memory_root = memory_root_relative()?;
	storage.with_lock(|guard| {
		let mut usage = scan_memory_usage(guard.dir(), &memory_root)?;
		let mut skipped = Vec::new();

		// Map and deduplicate destinations first (last entry wins); each
		// superseded duplicate is reported as skipped.
		let mut planned: Vec<Option<(String, MemoryPath, MemoryContent)>> = Vec::new();
		let mut destinations: HashMap<String, usize> = HashMap::new();
		for file in files {
			let Some(memory_path) = map_import_path(file.path()) else {
				skipped.push(ImportSkipped {
					path: file.path().to_string(),
					reason: "not a memory file path".to_string(),
				});
				continue;
			};
			let entry = (file.path().to_string(), memory_path.clone(), file.content().clone());
			if let Some(&index) = destinations.get(memory_path.as_str()) {
				if let Some(previous) = planned[index].take() {
					skipped.push(ImportSkipped {
						path: previous.0,
						reason: "duplicate destination".to_string(),
					});
				}
				planned[index] = Some(entry);
			} else {
				destinations.insert(memory_path.as_str().to_string(), planned.len());
				planned.push(Some(entry));
			}
		}

		let mut imported = Vec::new();
		for (original_path, memory_path, content) in planned.into_iter().flatten() {
			let new_size = content.as_str().len();
			let exists = usage.files.contains_key(memory_path.as_str());
			let old_size = usage.files.get(memory_path.as_str()).copied().unwrap_or(0);
			if !exists && usage.files.len() >= MAX_FILES {
				skipped.push(ImportSkipped {
					path: original_path,
					reason: format!("at most {MAX_FILES} memory files"),
				});
				continue;
			}
			let Some(new_total) = usage
				.total_bytes
				.checked_sub(old_size)
				.and_then(|value| value.checked_add(new_size))
			else {
				skipped.push(ImportSkipped {
					path: original_path,
					reason: format!("memories together must not exceed {TOTAL_MAX_BYTES} bytes"),
				});
				continue;
			};
			if new_total > TOTAL_MAX_BYTES {
				skipped.push(ImportSkipped {
					path: original_path,
					reason: format!("memories together must not exceed {TOTAL_MAX_BYTES} bytes"),
				});
				continue;
			}

			let relative = memory_root.join(&memory_relative(&memory_path)?)?;
			guard.write_file(&relative, content.as_str().as_bytes())?;
			usage.files.insert(memory_path.as_str().to_string(), new_size);
			usage.total_bytes = new_total;
			imported.push(MemoryFile {
				path: memory_path,
				content: content.as_str().to_string(),
				updated_at: Utc::now(),
			});
		}

		Ok(ImportReport {
			imported,
			skipped,
		})
	})
}

/// The memory tree as a zip archive: one deflate entry per file, no
/// directory entries, 0600 permissions. An empty tree yields a valid empty
/// archive.
pub fn export_memory_zip(root: &SafePath) -> Result<Vec<u8>> {
	let files = list_memory_files(root)?;

	let mut buf = std::io::Cursor::new(Vec::new());
	{
		let mut writer = ZipWriter::new(&mut buf);
		let options = SimpleFileOptions::default()
			.compression_method(CompressionMethod::Deflated)
			.unix_permissions(FILE_PERMISSION);
		for file in files {
			writer.start_file(file.path.as_str().to_string(), options).map_err(|e| {
				Error::FileSystem(format!("Failed to build the memory export: {e}"))
			})?;
			writer.write_all(file.content.as_bytes()).map_err(|e| {
				Error::FileSystem(format!("Failed to build the memory export: {e}"))
			})?;
		}
		writer
			.finish()
			.map_err(|e| Error::FileSystem(format!("Failed to build the memory export: {e}")))?;
	}

	Ok(buf.into_inner())
}

/// The memory files rendered as prompt sections (`### people/jane.md` plus
/// the content, frontmatter stripped). Uncapped: the caller's tree is
/// bounded at write time (`TOTAL_MAX_BYTES`), so the block cannot exceed
/// it. Empty when the account has no memories yet.
pub fn content_block(root: &SafePath) -> Result<String> {
	let all = list_memory_files(root)?;
	if all.is_empty() {
		return Ok(String::new());
	}

	let mut block = String::new();
	for file in all {
		block.push_str(&format!("### {}\n\n{}\n\n", file.path, strip_frontmatter(&file.content)));
	}
	Ok(block)
}

/// The content without its YAML frontmatter header: a gather request wants
/// the memory itself, not its metadata (the `### path` heading already
/// names the file). Lenient: no or unterminated frontmatter is content.
fn strip_frontmatter(content: &str) -> String {
	let mut lines = content.lines();
	if lines.next().is_none_or(|first| first.trim() != "---") {
		return content.to_string();
	}
	for (offset, line) in lines.enumerate() {
		if line.trim() == "---" {
			// skip the `---` fence itself and the blank line after it
			return content.lines().skip(offset + 2).collect::<Vec<_>>().join("\n");
		}
	}
	content.to_string()
}

/// The `profile.md` content, capped — the only full memory content a chat
/// prompt always carries. Empty (not an error) when the account has none.
pub fn profile_block(root: &SafePath, max_chars: usize) -> Result<String> {
	let profile = MemoryPath::try_new("profile.md")?;
	match read_memory_file(root, profile) {
		Ok(file) => Ok(file.content.chars().take(max_chars).collect()),
		Err(Error::NotFound(_)) => Ok(String::new()),
		Err(e) => Err(e),
	}
}

/// One plain path per memory. This is what the agent sees to decide which
/// memory is worth reading in full; descriptions from frontmatter stay out
/// so the prompt block grows only with the paths.
pub fn index_block(root: &SafePath) -> Result<String> {
	let all = list_memory_files(root)?;
	Ok(all.iter().map(|file| format!("- {}", file.path)).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
#[path = "memories.test.rs"]
mod test;
