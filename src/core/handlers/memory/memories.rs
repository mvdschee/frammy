use crate::{
	Error, Result,
	config::FILE_PERMISSION,
	core::{
		handlers::filesystem::{self, ConfinedDir, EntryKind},
		models::{
			auth::UserId,
			config::DataDir,
			filesystem::{RelativePath, SafePath},
			memory::memories::{
				FILE_MAX_BYTES, FOLDERS, ImportReport, ImportSkipped, ImportedFile, MAX_DEPTH,
				MemoryContent, MemoryFile, MemoryPath, TrashedMemory,
			},
		},
	},
};
use chrono::{DateTime, Utc};
use std::io::Write as _;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// Bounds keeping one account's memory tree small enough to inject into a
/// chat prompt and return in one list response.
const TOTAL_MAX_BYTES: usize = 256 * 1024;
const MAX_FILES: usize = 200;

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

fn memory_relative(path: &MemoryPath) -> Result<RelativePath> {
	RelativePath::try_new(path.as_str())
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

/// Creates or overwrites one memory file under `root`, enforcing the tree's
/// caps. The path and content arrive validated (`MemoryPath` /
/// `MemoryContent`); the parent directory is created on demand.
pub fn write_memory_file(
	root: &SafePath,
	path: MemoryPath,
	content: MemoryContent,
) -> Result<MemoryFile> {
	let root_dir = ConfinedDir::open_or_create_trusted(root)?;
	let existing = list_memory_files_in(&root_dir)?;
	if !existing.iter().any(|file| file.path.as_str() == path.as_str()) {
		if existing.len() >= MAX_FILES {
			return Err(Error::Chat(format!("at most {MAX_FILES} memory files")));
		}
		let existing_bytes: usize = existing.iter().map(|file| file.content.len()).sum();
		if existing_bytes + content.as_str().len() > TOTAL_MAX_BYTES {
			return Err(Error::Chat(format!(
				"memories together must not exceed {TOTAL_MAX_BYTES} bytes"
			)));
		}
	}

	let relative = memory_relative(&path)?;
	if let Some(parent) = relative.parent() {
		root_dir.create_dir_all(&parent)?;
	}
	root_dir.write_atomic(&relative, content.as_str().as_bytes())?;

	Ok(MemoryFile {
		path,
		updated_at: Utc::now(),
		content: content.as_str().to_string(),
	})
}

/// Moves one memory file into the trash, then prunes the directory it sat
/// in if that directory is now empty (the tree stays tidy without empty
/// folders). The move is a rename within the root, so a delete stays
/// undoable and agent-initiated deletes get the same safety.
pub fn delete_memory_file(root: &SafePath, path: MemoryPath) -> Result<()> {
	let Some(root_dir) = ConfinedDir::try_open_trusted(root)? else {
		return Err(Error::NotFound("memory not found".to_string()));
	};
	let relative = memory_relative(&path)?;
	if root_dir.regular_metadata(&relative).is_err() {
		return Err(Error::NotFound("memory not found".to_string()));
	}

	let entry = trash_entry_relative(Utc::now().timestamp_millis(), &path)?;
	if let Some(parent) = entry.parent() {
		root_dir.create_dir_all(&parent)?;
	}
	root_dir.rename(&relative, &entry)?;

	if let Some(parent) = relative.parent()
		&& !parent.as_str().is_empty()
		&& root_dir.is_dir_empty(&parent).unwrap_or(false)
	{
		let _ = root_dir.remove_empty_dir(&parent);
	}
	Ok(())
}

/// Moves the newest trash copy of `path` back to its original place. A live
/// file at that path blocks the restore (nothing is overwritten); the trash
/// copy stays, so the caller can free the path and try again.
pub fn restore_memory_file(root: &SafePath, path: MemoryPath) -> Result<()> {
	let Some(root_dir) = ConfinedDir::try_open_trusted(root)? else {
		return Err(Error::NotFound("memory not found".to_string()));
	};
	let relative = memory_relative(&path)?;
	if root_dir.exists(&relative)? {
		return Err(Error::Chat("a memory file already exists at this path".to_string()));
	}

	let entry = newest_trash_entry(&root_dir, &path)?
		.ok_or_else(|| Error::NotFound("memory not found".to_string()))?;
	// the delete may have pruned the now-empty parent directories, so the
	// destination's tree is rebuilt first (rename does not create parents)
	if let Some(parent) = relative.parent() {
		root_dir.create_dir_all(&parent)?;
	}
	root_dir.rename(&entry, &relative)?;

	// the timestamp directory is empty once its last file left
	if let Some(parent) = entry.parent()
		&& root_dir.is_dir_empty(&parent).unwrap_or(false)
	{
		let _ = root_dir.remove_empty_dir(&parent);
	}
	Ok(())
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
pub fn purge_expired_trash(root: &SafePath, cutoff: DateTime<Utc>) -> Result<()> {
	let Some(root_dir) = ConfinedDir::try_open_trusted(root)? else {
		return Ok(());
	};
	let trash = RelativePath::try_new(TRASH_DIR_NAME)?;
	let entries = match root_dir.read_dir(&trash) {
		Ok(entries) => entries,
		Err(_) => return Ok(()),
	};

	for entry in entries {
		let Ok(stamp) = entry.name.as_str().parse::<i64>() else {
			continue;
		};
		if entry.kind != EntryKind::Dir {
			continue;
		}
		if DateTime::from_timestamp_millis(stamp).is_some_and(|at| at < cutoff) {
			let rel = RelativePath::try_new(&format!("{TRASH_DIR_NAME}/{stamp}"))?;
			root_dir
				.remove_dir_all(&rel)
				.map_err(|e| Error::FileSystem(format!("Failed to purge {}: {e}", rel.as_str())))?;
		}
	}
	Ok(())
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

/// Bulk import: maps each offered file into the taxonomy, then writes what
/// fits. A bad path or a cap violation skips that one file (reported, not
/// fatal); a filesystem error aborts the whole batch. Caps are checked
/// against one snapshot of the tree plus what this batch already wrote — an
/// overwrite of an existing path is charged its full size again, so the
/// byte check is conservative.
pub fn import_memory_files(root: &SafePath, files: &[ImportedFile]) -> Result<ImportReport> {
	let root_dir = ConfinedDir::open_or_create_trusted(root)?;
	let existing = list_memory_files_in(&root_dir)?;

	let mut known: std::collections::HashSet<String> =
		existing.iter().map(|file| file.path.as_str().to_string()).collect();

	let mut file_count = existing.len();
	let mut total_bytes: usize = existing.iter().map(|file| file.content.len()).sum();

	let mut imported = Vec::new();
	let mut skipped = Vec::new();

	for file in files {
		let skip = |reason: String| ImportSkipped {
			path: file.path.clone(),
			reason,
		};

		let Some(memory_path) = map_import_path(&file.path) else {
			skipped.push(skip("not a memory file path".to_string()));
			continue;
		};
		let Ok(content) = MemoryContent::try_new(&file.content) else {
			skipped.push(skip(format!("over the {FILE_MAX_BYTES}-byte file limit")));
			continue;
		};

		let is_new = !known.contains(memory_path.as_str());
		if is_new {
			if file_count >= MAX_FILES {
				skipped.push(skip(format!("at most {MAX_FILES} memory files")));
				continue;
			}
			if total_bytes + content.as_str().len() > TOTAL_MAX_BYTES {
				skipped.push(skip(format!(
					"memories together must not exceed {TOTAL_MAX_BYTES} bytes"
				)));
				continue;
			}
		}

		// every write resolves the mapped path relative to the root handle and
		// creates its parent directories there
		let relative = memory_relative(&memory_path)?;
		if let Some(parent) = relative.parent() {
			root_dir.create_dir_all(&parent)?;
		}
		root_dir.write_atomic(&relative, content.as_str().as_bytes())?;

		known.insert(memory_path.as_str().to_string());
		if is_new {
			file_count += 1;
		}
		total_bytes += content.as_str().len();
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
