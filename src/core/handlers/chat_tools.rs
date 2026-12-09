use crate::{
	Error, Result,
	core::{
		handlers::filesystem,
		models::{
			chat::MediaType,
			filesystem::{ConversationPath, SafePath},
		},
	},
	services::{
		image_processing,
		providers::{ToolCall, ToolDef},
	},
};
use serde_json::Value;
use std::fs;

/// Hard caps so a tool call cannot exhaust memory or flood the context.
const READ_MAX_BYTES: usize = 64 * 1024;
const WRITE_MAX_BYTES: usize = 256 * 1024;
const LIST_MAX_ENTRIES: usize = 200;
/// Cap on the image bytes `view_image` will hand to the model; comfortably
/// above the post-processing attachment maximum.
const IMAGE_MAX_BYTES: usize = 5 * 1024 * 1024;

/// What one tool produced for the model: text, or text plus an image the
/// model should see (a multimodal tool result).
pub enum ToolOutput {
	Text(String),
	Image {
		media_type: MediaType,
		data: Vec<u8>,
		/// Persisted text describing the image, kept in history when the
		/// image itself is not replayed.
		note: String,
	},
}

/// Tools offered to the model, in a stable order. Every path tool is scoped
/// to the session workspace.
pub fn registered_tools(_workspace: &ConversationPath) -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "get_current_time".to_string(),
			description: "Returns the current UTC time in RFC 3339 format.".to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {},
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "list_files".to_string(),
			description: "Lists files and directories in the workspace, recursively. \
			              Paths are relative to the workspace root."
				.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "Optional subdirectory to list; defaults to the workspace root."
					}
				},
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "read_file".to_string(),
			description: "Reads a text file from the workspace (UTF-8, max 64 KiB). \
			              Paths are relative to the workspace root."
				.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "File path relative to the workspace root."
					}
				},
				"required": ["path"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "write_file".to_string(),
			description: "Creates or overwrites a text file in the workspace (max 256 KiB). \
			              Paths are relative to the workspace root; parent directories are created."
				.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "File path relative to the workspace root."
					},
					"content": {
						"type": "string",
						"description": "Full file content (replaces any existing file)."
					}
				},
				"required": ["path", "content"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "view_image".to_string(),
			description: "Loads an image from the workspace so you can see it. Use it for \
			              images under attachments/ (files a user attached), e.g. after older \
			              messages dropped out of context or when you need to look again."
				.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "Image file path relative to the workspace root."
					}
				},
				"required": ["path"],
				"additionalProperties": false
			}),
		},
	]
}

/// Executes one tool call inside `workspace`.
/// Returns the tool output (or a tool error) for the model.
pub fn execute_tool(call: &ToolCall, workspace: &ConversationPath) -> Result<ToolOutput> {
	let args = if call.arguments_json.trim().is_empty() {
		Value::Object(serde_json::Map::new())
	} else {
		serde_json::from_str(&call.arguments_json)
			.map_err(|e| Error::Chat(format!("tool {} arguments: {e}", call.name)))?
	};

	match call.name.as_str() {
		"get_current_time" => get_current_time().map(ToolOutput::Text),
		"list_files" => {
			list_files(workspace, arg_path(&args, "path")?.as_deref()).map(ToolOutput::Text)
		},
		"read_file" => read_file(workspace, require_path(&args, "path")?).map(ToolOutput::Text),
		"write_file" => {
			write_file(workspace, require_path(&args, "path")?, &require_str(&args, "content")?)
				.map(ToolOutput::Text)
		},
		"view_image" => view_image(workspace, require_path(&args, "path")?),
		other => Err(Error::Chat(format!("unknown tool {other}"))),
	}
}

// --- Argument helpers ---

fn arg_path(args: &Value, key: &str) -> Result<Option<String>> {
	match args.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(Value::String(s)) => Ok(Some(s.clone())),
		Some(_) => Err(Error::Chat(format!("tool argument {key} must be a string"))),
	}
}

fn require_path(args: &Value, key: &str) -> Result<String> {
	arg_path(args, key)?.ok_or_else(|| Error::Chat(format!("missing tool argument {key}")))
}

fn require_str(args: &Value, key: &str) -> Result<String> {
	require_path(args, key)
}

// --- Tools ---

fn get_current_time() -> Result<String> {
	Ok(chrono::Utc::now().to_rfc3339())
}

/// Resolves a model-supplied relative path against the workspace. This is the
/// confinement point: anything traversing above the workspace is rejected.
fn resolve_in_workspace(workspace: &ConversationPath, relative: &str) -> Result<SafePath> {
	filesystem::safe_path(workspace.as_str(), relative)
}

fn list_files(workspace: &ConversationPath, relative: Option<&str>) -> Result<String> {
	let base = resolve_in_workspace(workspace, relative.unwrap_or("."))?;

	let mut entries = Vec::new();
	let mut stack = vec![base];
	while let Some(dir) = stack.pop() {
		let read = fs::read_dir(dir.as_str())
			.map_err(|e| Error::Chat(format!("cannot list {}: {e}", relative.unwrap_or("."))))?;
		for entry in read {
			let entry = entry.map_err(|e| Error::Chat(format!("cannot list: {e}")))?;
			let path = entry.path();
			let name = path
				.strip_prefix(workspace.as_str())
				.map(|p| p.to_string_lossy().to_string())
				.unwrap_or_else(|_| path.to_string_lossy().to_string());
			if path.is_dir() {
				entries.push(format!("{name}/"));
				stack.push(SafePath::from(path.to_string_lossy().to_string()));
			} else {
				entries.push(name);
			}
			if entries.len() >= LIST_MAX_ENTRIES {
				return Ok(format!(
					"{} entries (list truncated)\n{}",
					entries.len(),
					entries.join("\n")
				));
			}
		}
	}

	if entries.is_empty() {
		return Ok("(empty workspace)".to_string());
	}

	entries.sort();
	Ok(entries.join("\n"))
}

fn read_file(workspace: &ConversationPath, relative: String) -> Result<String> {
	let path = resolve_in_workspace(workspace, &relative)?;

	if !filesystem::check_path_exists(&path) {
		return Err(Error::Chat(format!("{relative} does not exist")));
	}

	let bytes = filesystem::read_file(&path)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;

	if bytes.len() > READ_MAX_BYTES {
		return Err(Error::Chat(format!(
			"{relative} is {} bytes, over the {READ_MAX_BYTES}-byte read limit",
			bytes.len()
		)));
	}

	String::from_utf8(bytes).map_err(|_| Error::Chat(format!("{relative} is not valid UTF-8")))
}

fn write_file(workspace: &ConversationPath, relative: String, content: &str) -> Result<String> {
	if content.len() > WRITE_MAX_BYTES {
		return Err(Error::Chat(format!(
			"content is {} bytes, over the {WRITE_MAX_BYTES}-byte write limit",
			content.len()
		)));
	}

	let path = resolve_in_workspace(workspace, &relative)?;

	if let Some(parent) = filesystem::parent_dir(&path) {
		filesystem::create_dir(&parent)
			.map_err(|e| Error::Chat(format!("cannot create parent of {relative}: {e}")))?;
	}

	// reuse the app's 0600 file writer via a SafePath on the resolved path
	filesystem::write_file(&path, content.as_bytes())
		.map_err(|e| Error::Chat(format!("cannot write {relative}: {e}")))?;

	Ok(format!("wrote {relative} ({} bytes)", content.len()))
}

/// Reads an image file from the workspace and returns it as an image part
/// the model can see. Only bytes that sniff to a known media type are
/// accepted; text files should go through `read_file`.
fn view_image(workspace: &ConversationPath, relative: String) -> Result<ToolOutput> {
	let path = resolve_in_workspace(workspace, &relative)?;

	if !filesystem::check_path_exists(&path) {
		return Err(Error::Chat(format!("{relative} does not exist")));
	}

	let bytes = filesystem::read_file(&path)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;

	if bytes.len() > IMAGE_MAX_BYTES {
		return Err(Error::Chat(format!(
			"{relative} is {} bytes, over the {IMAGE_MAX_BYTES}-byte image limit",
			bytes.len()
		)));
	}

	let media_type = image_processing::sniff(&bytes)
		.ok_or_else(|| Error::Chat(format!("{relative} is not an image file")))?;

	Ok(ToolOutput::Image {
		media_type,
		note: format!("image loaded: {relative} ({})", media_type.as_str()),
		data: bytes,
	})
}
