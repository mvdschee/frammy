use crate::{
	Error, Result,
	config::FILE_PERMISSION,
	core::{
		handlers::filesystem,
		models::{
			auth::UserId,
			config::DataDir,
			filesystem::SafePath,
			memories::{ImportReport, ImportSkipped, ImportedFile, MemoryFile, MemoryPath},
		},
	},
};
use chrono::Utc;
use std::{fs, io::Write as _};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// Bounds keeping one account's memory tree small enough to inject into a
/// chat prompt and return in one list response.
const FILE_MAX_BYTES: usize = 64 * 1024;
const TOTAL_MAX_BYTES: usize = 256 * 1024;
const MAX_FILES: usize = 200;
const MAX_DEPTH: usize = 4;

/// How much memory content one prompt (chat system prompt, gather request)
/// carries at most.
pub const PROMPT_MAX_CHARS: usize = 32 * 1024;

/// How much of `profile.md` one chat system prompt carries. The profile is
/// the only full content always in context; everything else is on demand.
pub const PROFILE_MAX_CHARS: usize = 4 * 1024;

/// Where one account's memories live on disk:
/// `{data_dir}/{user_id}/memories/`.
pub fn memories_dir(data_dir: &DataDir, user_id: UserId) -> Result<SafePath> {
	filesystem::safe_path(data_dir.as_str(), &format!("{user_id}/memories"))
}

/// The tree's taxonomy: `profile.md` at the root, everything else inside
/// `people/`, `projects/`, `topics/` or `areas/` (nesting allowed below a
/// folder). Enforced on the path itself so weak models cannot invent
/// folders; a rejected tool call self-corrects via the error text.
const FOLDERS: [&str; 4] = ["people", "projects", "topics", "areas"];

/// Validates a client- or model-supplied memory path: traversal-free via
/// `validate_relative`, then the tree's own rules (taxonomy, depth) on top.
fn validate_memory_path(raw: &str) -> Result<MemoryPath> {
	// traversal and malformed input are client errors, not filesystem errors
	let relative = filesystem::validate_relative(raw)
		.map_err(|e| Error::Chat(format!("invalid memory path: {e}")))?;
	let path = relative.as_str().trim_end_matches('/').to_string();

	if path.is_empty() {
		return Err(Error::Chat("memory path must not be empty".to_string()));
	}
	if !path.ends_with(".md") {
		return Err(Error::Chat("memory files must be .md".to_string()));
	}
	if path.split('/').any(|part| part.starts_with('.')) {
		return Err(Error::Chat("memory paths must not contain dot files".to_string()));
	}
	if path.split('/').count() > MAX_DEPTH {
		return Err(Error::Chat(format!("memory paths go at most {MAX_DEPTH} levels deep")));
	}

	let parts: Vec<&str> = path.split('/').collect();
	let allowed = match parts.first() {
		Some(&"profile.md") => parts.len() == 1,
		Some(folder) if FOLDERS.contains(folder) => true,
		_ => false,
	};
	if !allowed {
		return Err(Error::Chat(format!(
			"memory files live in people/, projects/, topics/ or areas/, or are profile.md — got {path}"
		)));
	}

	Ok(MemoryPath::from(path))
}

/// All memory files under `root`, sorted by path. Dot files and symlinks
/// are skipped (the same escape-hatch rule the workspace file route
/// applies); the walk stops at the caps so a huge tree cannot flood the
/// response or the prompt.
pub fn list_memory_files(root: &SafePath) -> Result<Vec<MemoryFile>> {
	let mut files = Vec::new();
	let mut total_bytes = 0usize;
	walk(root, root, 0, &mut files, &mut total_bytes)?;
	files.sort_by(|a, b| a.path.cmp(&b.path));
	Ok(files)
}

fn walk(
	root: &SafePath,
	dir: &SafePath,
	depth: usize,
	files: &mut Vec<MemoryFile>,
	total_bytes: &mut usize,
) -> Result<()> {
	if depth > MAX_DEPTH || files.len() >= MAX_FILES || *total_bytes >= TOTAL_MAX_BYTES {
		return Ok(());
	}

	let entries = match fs::read_dir(dir.as_str()) {
		Ok(entries) => entries,
		// A fresh account has no memories directory yet; that is an empty list.
		Err(_) if dir.as_str() == root.as_str() => return Ok(()),
		Err(e) => return Err(Error::FileSystem(format!("Failed to read {}: {e}", dir.as_str()))),
	};

	for entry in entries {
		let entry = entry
			.map_err(|e| Error::FileSystem(format!("Failed to list {}: {e}", dir.as_str())))?;
		// symlink_metadata: a symlinked entry (file or dir) is skipped, so the
		// tree cannot point outside the memories root.
		let metadata = match fs::symlink_metadata(entry.path()) {
			Ok(metadata) => metadata,
			Err(_) => continue,
		};
		let name = entry.file_name().to_string_lossy().to_string();
		if name.starts_with('.') {
			continue;
		}

		if metadata.is_dir() {
			let child = filesystem::safe_path(dir.as_str(), &name)?;
			walk(root, &child, depth + 1, files, total_bytes)?;
		} else if metadata.is_file() && name.ends_with(".md") {
			if files.len() >= MAX_FILES || *total_bytes >= TOTAL_MAX_BYTES {
				return Ok(());
			}
			let raw = entry.path().to_string_lossy().to_string();
			let stripped = raw.strip_prefix(root.as_str()).unwrap_or(&name).to_string();
			let relative = filesystem::validate_relative(&stripped)?;
			let content =
				read_content(&SafePath::from(entry.path().to_string_lossy().to_string()))?;
			*total_bytes += content.len();
			files.push(MemoryFile {
				path: MemoryPath::from(relative.as_str().trim_start_matches('/').to_string()),
				updated_at: modified_at(&entry.path())?,
				content,
			});
		}
	}

	Ok(())
}

/// One memory file's content, by its validated path.
pub fn read_memory_file(root: &SafePath, raw_path: &str) -> Result<MemoryFile> {
	let path = validate_memory_path(raw_path)?;
	let full = full_path(root, &path)?;

	// existence first, so a missing file is a normal not-found rather than
	// a filesystem error from the read
	if !filesystem::check_path_exists(&full) {
		return Err(Error::NotFound("memory not found".to_string()));
	}
	let content = read_content(&full)?;
	let metadata = fs::symlink_metadata(full.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to stat {}: {e}", full.as_str())))?;
	Ok(MemoryFile {
		path,
		updated_at: metadata.modified().map(|t| t.into()).unwrap_or_else(|_| Utc::now()),
		content,
	})
}

/// Creates or overwrites one memory file under `root`, enforcing the tree's
/// caps. The parent directory is created on demand.
pub fn write_memory_file(root: &SafePath, raw_path: &str, content: &str) -> Result<MemoryFile> {
	let path = validate_memory_path(raw_path)?;
	if content.len() > FILE_MAX_BYTES {
		return Err(Error::Chat(format!("memory file must not exceed {FILE_MAX_BYTES} bytes")));
	}

	let existing = list_memory_files(root)?;
	if !existing.iter().any(|file| file.path.as_str() == path.as_str()) {
		if existing.len() >= MAX_FILES {
			return Err(Error::Chat(format!("at most {MAX_FILES} memory files")));
		}
		let existing_bytes: usize = existing.iter().map(|file| file.content.len()).sum();
		if existing_bytes + content.len() > TOTAL_MAX_BYTES {
			return Err(Error::Chat(format!(
				"memories together must not exceed {TOTAL_MAX_BYTES} bytes"
			)));
		}
	}

	filesystem::write_file_under(root.as_str(), path.as_str(), content.as_bytes())?;

	Ok(MemoryFile {
		path,
		updated_at: Utc::now(),
		content: content.to_string(),
	})
}

/// Removes one memory file, then prunes the directory it sat in if that
/// directory is now empty (the tree stays tidy without empty folders).
pub fn delete_memory_file(root: &SafePath, raw_path: &str) -> Result<()> {
	let path = validate_memory_path(raw_path)?;
	let full = full_path(root, &path)?;

	let metadata = fs::symlink_metadata(full.as_str())
		.map_err(|_| Error::NotFound("memory not found".to_string()))?;
	if !metadata.is_file() {
		return Err(Error::NotFound("memory not found".to_string()));
	}
	fs::remove_file(full.as_str())
		.map_err(|e| Error::FileSystem(format!("Failed to remove {}: {e}", full.as_str())))?;

	if let Some(parent) = filesystem::parent_dir(&full)
		&& fs::read_dir(parent.as_str()).is_ok_and(|mut entries| entries.next().is_none())
	{
		let _ = fs::remove_dir(parent.as_str());
	}
	Ok(())
}

/// Maps an import's client-side path into the tree's taxonomy. Paths from a
/// foreign export rarely follow the tree's rules, so: `profile.md` (any case)
/// stays put, a first folder matching the taxonomy is kept (lowercased),
/// everything else lands under `topics/`. Dot segments are treated as junk
/// from the source tree, not as hidden files. `None` for anything that would
/// still not validate (non-`.md`, over-deep).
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
		// an unknown top folder keeps its shape, but under topics/
		let mut mapped = vec!["topics".to_string()];
		mapped.append(&mut parts);
		mapped.join("/")
	};

	validate_memory_path(&mapped).ok()
}

/// Bulk import: maps each offered file into the taxonomy, then writes what
/// fits. A bad path or a cap violation skips that one file (reported, not
/// fatal); a filesystem error aborts the whole batch. Caps are checked
/// against one snapshot of the tree plus what this batch already wrote — an
/// overwrite of an existing path is charged its full size again, so the
/// byte check is conservative.
pub fn import_memory_files(root: &SafePath, files: &[ImportedFile]) -> Result<ImportReport> {
	let existing = list_memory_files(root)?;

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
		if file.content.len() > FILE_MAX_BYTES {
			skipped.push(skip(format!("over the {FILE_MAX_BYTES}-byte file limit")));
			continue;
		}

		let is_new = !known.contains(memory_path.as_str());
		if is_new {
			if file_count >= MAX_FILES {
				skipped.push(skip(format!("at most {MAX_FILES} memory files")));
				continue;
			}
			if total_bytes + file.content.len() > TOTAL_MAX_BYTES {
				skipped.push(skip(format!(
					"memories together must not exceed {TOTAL_MAX_BYTES} bytes"
				)));
				continue;
			}
		}

		// every write goes through filesystem::write_file_under: the mapped
		// path is validated, normalized and confined to the root via
		// safe_path, and parent directories are created there
		filesystem::write_file_under(root.as_str(), memory_path.as_str(), file.content.as_bytes())?;

		known.insert(memory_path.as_str().to_string());
		if is_new {
			file_count += 1;
		}
		total_bytes += file.content.len();
		imported.push(MemoryFile {
			path: memory_path,
			content: file.content.clone(),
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
/// the content), capped at `max_chars`. Empty when the account has no
/// memories yet.
pub fn content_block(root: &SafePath, max_chars: usize) -> Result<String> {
	let all = list_memory_files(root)?;
	if all.is_empty() {
		return Ok(String::new());
	}

	let mut block = String::new();
	for file in all {
		if block.chars().count() + file.content.chars().count() > max_chars {
			break;
		}
		block.push_str(&format!("### {}\n\n{}\n\n", file.path, file.content));
	}
	Ok(block)
}

/// The `profile.md` content, capped — the only full memory content a chat
/// prompt always carries. Empty (not an error) when the account has none.
pub fn profile_block(root: &SafePath, max_chars: usize) -> Result<String> {
	match read_memory_file(root, "profile.md") {
		Ok(file) => Ok(file.content.chars().take(max_chars).collect()),
		Err(Error::NotFound(_)) => Ok(String::new()),
		Err(e) => Err(e),
	}
}

/// One line per memory: `path — description`, taken from the file's YAML
/// frontmatter (`description: …`). This is what the agent sees to decide
/// which memory is worth reading in full.
pub fn index_block(root: &SafePath) -> Result<String> {
	let all = list_memory_files(root)?;
	Ok(all
		.iter()
		.map(|file| match frontmatter_description(&file.content) {
			Some(description) => format!("- {} — {description}", file.path),
			None => format!("- {}", file.path),
		})
		.collect::<Vec<_>>()
		.join("\n"))
}

/// The `description:` value between `---` frontmatter markers. Lenient:
/// quotes are stripped, a missing or odd frontmatter simply yields none.
fn frontmatter_description(content: &str) -> Option<String> {
	let mut lines = content.lines();
	if lines.next()?.trim() != "---" {
		return None;
	}
	for line in lines {
		let line = line.trim();
		if line == "---" {
			break;
		}
		if let Some(rest) = line.strip_prefix("description:") {
			let value = rest.trim().trim_matches('"').trim_matches('\'').trim();
			if !value.is_empty() {
				return Some(value.to_string());
			}
		}
	}
	None
}

/// Confined absolute path of one memory file. Fails closed: any join error
/// reads as an invalid path, not a filesystem error.
fn full_path(root: &SafePath, path: &MemoryPath) -> Result<SafePath> {
	filesystem::safe_path(root.as_str(), path.as_str())
		.map_err(|_| Error::Chat("invalid memory path".to_string()))
}

/// UTF-8 content of a regular file, rejecting symlinks and anything over
/// the per-file cap before reading.
fn read_content(path: &SafePath) -> Result<String> {
	let bytes = filesystem::read_regular_file(path, FILE_MAX_BYTES as u64)?;
	String::from_utf8(bytes).map_err(|_| Error::FileSystem("memory file is not UTF-8".to_string()))
}

fn modified_at(path: &std::path::Path) -> Result<chrono::DateTime<chrono::Utc>> {
	Ok(fs::symlink_metadata(path)?.modified().map(|t| t.into()).unwrap_or_else(|_| Utc::now()))
}

#[cfg(test)]
#[path = "memories.test.rs"]
mod test;
