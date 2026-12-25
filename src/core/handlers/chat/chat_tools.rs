use crate::{
	Error, Result,
	core::{
		handlers::{filesystem, memory::memories},
		models::{
			chat::conversations::MediaType,
			filesystem::{ConversationPath, RelativePath, ReplaceAll, SafePath, ToolWorkspace},
			memory::memories::{MemoryContent, MemoryPath},
		},
		prompts,
	},
	services::{
		image_processing,
		providers::{ToolCall, ToolDef},
		screenshot::{self, ScreenshotHeight, ScreenshotWidth},
		search::{
			MaxFetchChars, RegisteredSearchProvider, SearchHit, SearchOptions, SearchProvider,
			SearchQuery, WebUrl,
		},
	},
	utils::json_error_location,
};
use serde_json::Value;
use std::fs;

/// Max tool-call rounds per user message, so a looping model cannot spin.
/// Building a design takes many file edits in a row, so the bound is
/// generous while still capping a runaway loop.
pub const MAX_TOOL_ROUNDS: usize = 48;

/// Memory jobs only touch a handful of memory files; the tighter bound keeps
/// a looping extraction cheap.
pub const MAX_MEMORY_TOOL_ROUNDS: usize = 12;

/// Hard caps so a tool call cannot exhaust memory or flood the context.
const READ_MAX_BYTES: usize = 64 * 1024;
const WRITE_MAX_BYTES: usize = 256 * 1024;
const LIST_MAX_ENTRIES: usize = 200;
/// Cap on the image bytes `view_image` will hand to the model; comfortably
/// above the post-processing attachment maximum.
const IMAGE_MAX_BYTES: usize = 5 * 1024 * 1024;
/// Cap on the bytes `share_file` will share and the workspace-file route
/// will serve; matches the upload attachment maximum.
pub const SHARE_MAX_BYTES: usize = 25 * 1024 * 1024;
/// Hits per `web_search` call: enough to pick a fetch target, small enough
/// to keep the result out of the context budget.
const SEARCH_MAX_RESULTS: u8 = 5;
/// Cap on the markdown characters `web_fetch` returns, so one page cannot
/// flood the context.
const FETCH_MAX_CHARS: usize = 50_000;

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

/// The confined directories tools work in: the workspace the file tools work
/// in (the linked artifact's folder, or the conversation's own workspace), the
/// conversation workspace where user attachments stay (`view_image` falls back
/// to it), and the account's memory tree (the `save_memory` tool's base).
/// `search` is the registered search provider; `None` means web search is off
/// or the user has no key, and the web tools are not offered at all.
#[derive(Clone)]
pub struct ToolContext {
	pub workspace: ToolWorkspace,
	pub attachments: ConversationPath,
	pub memories: SafePath,
	pub search: Option<RegisteredSearchProvider>,
}

/// Tools offered to the model, in a stable order. Path tools are scoped to
/// the session workspace; `save_memory` to the account's memory tree; the
/// web tools appear only when a search provider is configured.
pub fn registered_tools(ctx: &ToolContext) -> Vec<ToolDef> {
	let mut tools = workspace_tools();
	tools.extend(memory_tools());
	if ctx.search.is_some() {
		tools.extend(web_tools());
	}
	tools
}

/// The web tools: search (titles + descriptions) and fetch (one page as
/// markdown), served by the configured search provider.
fn web_tools() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "web_search".to_string(),
			description: "Searches the web and returns titles, URLs and short descriptions. \
				Report the findings in your reply: summarize what you found and cite the \
				titles with their URLs, then fetch a page with web_fetch only when you \
				need more detail than the descriptions give."
				.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"query": {
						"type": "string",
						"description": "The search query."
					}
				},
				"required": ["query"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "web_fetch".to_string(),
			description: "Fetches a web page by URL and returns its content as markdown (truncated at a size cap)."
				.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"url": {
						"type": "string",
						"description": "The http or https page URL to read."
					}
				},
				"required": ["url"],
				"additionalProperties": false
			}),
		},
	]
}

/// The session-workspace tools: files, images and sharing.
fn workspace_tools() -> Vec<ToolDef> {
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
			description: "Lists workspace files and directories recursively.".to_string(),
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
			description: "Reads a UTF-8 text file from the workspace (max 64 KiB).".to_string(),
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
			description: "Creates or overwrites a UTF-8 text file in the workspace (max 256 KiB), \
			              creating parent directories."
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
			name: "edit_file".to_string(),
			description:
				"Edits an existing UTF-8 text file in the workspace by replacing an exact \
			              string. `old_string` must match exactly once unless `replace_all` is true. \
			              Use this to change part of a file instead of rewriting it with write_file."
					.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "File path relative to the workspace root."
					},
					"old_string": {
						"type": "string",
						"description": "Exact text to replace; must be non-empty."
					},
					"new_string": {
						"type": "string",
						"description": "Replacement text."
					},
					"replace_all": {
						"type": "boolean",
						"description": "Replace every match instead of requiring a unique one (default false)."
					}
				},
				"required": ["path", "old_string", "new_string"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "view_image".to_string(),
			description: "Loads a workspace image (e.g. a user attachment) so you can see it \
			              again after it left your context."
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
		ToolDef {
			name: "render_preview".to_string(),
			description: "Renders a page from the workspace (default `index.html`) in a headless \
			              browser and returns a PNG screenshot you can see. Use it to check how a \
			              design looks after editing, before presenting the change."
				.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "Page path relative to the workspace root (default index.html)."
					},
					"width": {
						"type": "integer",
						"description": "Viewport width in pixels (default 1280, max 2560)."
					},
					"height": {
						"type": "integer",
						"description": "Viewport height in pixels (default 800, max 2560)."
					}
				},
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "share_file".to_string(),
			description: "Gives a workspace file to the user in the chat as a file card."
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
	]
}

/// The memory tools alone (`read_memory`, `save_memory`, `delete_memory`),
/// for callers that have an account's memory tree but no conversation
/// workspace — the background memory extraction job.
pub fn memory_tools() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "read_memory".to_string(),
			description: prompts::READ_MEMORY_TOOL.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "Memory path relative to the memory root, ending in .md."
					}
				},
				"required": ["path"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "save_memory".to_string(),
			description: format!("{}\n\n{}", prompts::SAVE_MEMORY_TOOL, prompts::MEMORY_STYLE),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "Memory path relative to the memory root, ending in .md."
					},
					"content": {
						"type": "string",
						"description": "Full memory file content (replaces any existing file)."
					}
				},
				"required": ["path", "content"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "delete_memory".to_string(),
			description: prompts::DELETE_MEMORY_TOOL.to_string(),
			parameters: serde_json::json!({
					"type": "object",
					"properties": {
						"path": {
							"type": "string",
							"description": "Memory path relative to the memory root, ending in .md."
						}
					},
				"required": ["path"],
				"additionalProperties": false
			}),
		},
	]
}

/// Executes one tool call inside the tool context.
/// Returns the tool output (or a tool error) for the model.
pub fn execute_tool(call: &ToolCall, ctx: &ToolContext) -> Result<ToolOutput> {
	let args = parse_arguments(call)?;

	match call.name.as_str() {
		"get_current_time" => get_current_time().map(ToolOutput::Text),
		"list_files" => list_files(ctx, arg_relative(&args, "path")?).map(ToolOutput::Text),
		"read_file" => read_file(ctx, require_relative(&args, "path")?).map(ToolOutput::Text),
		"write_file" => write_file(
			ctx,
			require_relative(&args, "path")?,
			&require_string_arg(&args, "content")?,
		)
		.map(ToolOutput::Text),
		"edit_file" => edit_file(
			ctx,
			require_relative(&args, "path")?,
			&require_string_arg(&args, "old_string")?,
			&require_string_arg(&args, "new_string")?,
			arg_replace_all(&args)?,
		)
		.map(ToolOutput::Text),
		"view_image" => view_image(ctx, require_relative(&args, "path")?),
		"render_preview" => render_preview(
			ctx,
			arg_relative(&args, "path")?,
			arg_dimension(&args, "width", screenshot::DEFAULT_WIDTH, ScreenshotWidth::try_new)?,
			arg_dimension(&args, "height", screenshot::DEFAULT_HEIGHT, ScreenshotHeight::try_new)?,
		),
		"share_file" => share_file(ctx, require_relative(&args, "path")?),
		"read_memory" | "save_memory" | "delete_memory" => execute_memory_tool(call, &ctx.memories),
		other => Err(Error::Chat(format!("unknown tool {other}"))),
	}
}

/// Executes one web tool call (`web_search`, `web_fetch`) against the
/// registered search provider. Async and pure network IO, so the tool loop
/// awaits it directly instead of `spawn_blocking`. The web tools are only
/// offered when a provider is configured; a call without one falls through
/// to [`execute_tool`]'s unknown-tool arm, which reaches here as an error.
pub async fn execute_web_tool(call: &ToolCall, ctx: &ToolContext) -> Result<ToolOutput> {
	let provider = ctx
		.search
		.as_ref()
		.ok_or_else(|| Error::Chat("no search provider is configured".to_string()))?;
	let args = parse_arguments(call)?;

	match call.name.as_str() {
		"web_search" => {
			let query = SearchQuery::try_new(&require_string_arg(&args, "query")?)?;
			let outcome = provider
				.search(
					&query,
					&SearchOptions {
						max_results: SEARCH_MAX_RESULTS,
					},
				)
				.await?;
			Ok(ToolOutput::Text(format_search(&outcome.hits)))
		},
		"web_fetch" => {
			let url = WebUrl::try_new(&require_string_arg(&args, "url")?)?;
			let page = provider.fetch(&url, MaxFetchChars::try_new(FETCH_MAX_CHARS)?).await?;
			let mut text = page.markdown;
			if page.truncated {
				text.push_str("\n\n[content truncated]");
			}
			Ok(ToolOutput::Text(text))
		},
		other => Err(Error::Chat(format!("unknown tool {other}"))),
	}
}

/// Formats search hits for the model: title, URL, short description per
/// hit, publication date when the provider supplies one. The header frames
/// the block as findings to report, not raw material to fetch through.
fn format_search(hits: &[SearchHit]) -> String {
	if hits.is_empty() {
		return "No results found.".to_string();
	}
	let mut out = String::from("Web search results:\n\n");
	for hit in hits {
		out.push_str(&hit.title);
		out.push('\n');
		out.push_str(&hit.url);
		out.push('\n');
		if !hit.snippet.is_empty() {
			out.push_str(&hit.snippet);
			out.push('\n');
		}
		if let Some(published) = &hit.published {
			out.push_str("Published: ");
			out.push_str(published);
			out.push('\n');
		}
		out.push('\n');
	}
	out
}

/// Executes one memory tool call against an account's memory tree. Needs no
/// conversation workspace, so background jobs can run the memory tools
/// without a `ToolContext`.
pub fn execute_memory_tool(call: &ToolCall, memories: &SafePath) -> Result<ToolOutput> {
	let args = parse_arguments(call)?;

	match call.name.as_str() {
		"read_memory" => {
			read_memory(memories, require_memory_path(&args, "path")?).map(ToolOutput::Text)
		},
		"save_memory" => save_memory(
			memories,
			require_memory_path(&args, "path")?,
			require_memory_content(&args, "content")?,
		)
		.map(ToolOutput::Text),
		"delete_memory" => {
			delete_memory(memories, require_memory_path(&args, "path")?).map(ToolOutput::Text)
		},
		other => Err(Error::Chat(format!("unknown tool {other}"))),
	}
}

/// The JSON object a tool call carries, or an empty object when the model
/// sent none.
fn parse_arguments(call: &ToolCall) -> Result<Value> {
	if call.arguments_json.trim().is_empty() {
		return Ok(Value::Object(serde_json::Map::new()));
	}
	serde_json::from_str(&call.arguments_json).map_err(|e| {
		Error::Chat(format!("tool {} arguments at {}", call.name, json_error_location(&e)))
	})
}

// --- Argument helpers ---

fn arg_path(args: &Value, key: &str) -> Result<Option<String>> {
	match args.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(Value::String(s)) => Ok(Some(s.clone())),
		Some(_) => Err(Error::Chat(format!("tool argument {key} must be a string"))),
	}
}

fn require_string_arg(args: &Value, key: &str) -> Result<String> {
	arg_path(args, key)?.ok_or_else(|| Error::Chat(format!("missing tool argument {key}")))
}

/// Parses a model-supplied relative path argument and validates it into a
/// `RelativePath` — the confinement point for path arguments.
fn arg_relative(args: &Value, key: &str) -> Result<Option<RelativePath>> {
	match arg_path(args, key)? {
		None => Ok(None),
		Some(raw) => filesystem::validate_relative(&raw)
			.map(Some)
			.map_err(|e| Error::Chat(format!("tool argument {key}: {e}"))),
	}
}

fn require_relative(args: &Value, key: &str) -> Result<RelativePath> {
	arg_relative(args, key)?.ok_or_else(|| Error::Chat(format!("missing tool argument {key}")))
}

/// Parses the optional `replace_all` flag for `edit_file`; absent means the
/// `old_string` must match exactly once.
fn arg_replace_all(args: &Value) -> Result<ReplaceAll> {
	match args.get("replace_all") {
		None | Some(Value::Null) => Ok(ReplaceAll::new(false)),
		Some(Value::Bool(value)) => Ok(ReplaceAll::new(*value)),
		Some(_) => Err(Error::Chat("tool argument replace_all must be a boolean".to_string())),
	}
}

/// Parses an optional model-supplied viewport dimension and validates it
/// through the dimension type's `try_new`, where the bounds live.
fn arg_dimension<T>(
	args: &Value,
	key: &str,
	default: u32,
	build: fn(u32) -> Result<T>,
) -> Result<T> {
	let raw = match args.get(key) {
		None | Some(Value::Null) => default,
		Some(Value::Number(value)) => {
			value.as_u64().and_then(|value| u32::try_from(value).ok()).ok_or_else(|| {
				Error::Chat(format!("tool argument {key} must be a positive integer"))
			})?
		},
		Some(_) => return Err(Error::Chat(format!("tool argument {key} must be a number"))),
	};
	build(raw).map_err(|e| Error::Chat(format!("tool argument {key}: {e}")))
}

/// Parses a model-supplied memory path argument and validates it into a
/// `MemoryPath` (traversal, `.md`, taxonomy, depth) — the same gate the
/// workspace path arguments go through at parse time.
fn require_memory_path(args: &Value, key: &str) -> Result<MemoryPath> {
	require_string_arg(args, key)
		.and_then(|raw| MemoryPath::try_new(&raw))
		.map_err(|e| Error::Chat(format!("tool argument {key}: {e}")))
}

/// Parses a model-supplied memory content argument into a `MemoryContent`
/// (per-file byte cap), like the workspace `write_file` content cap.
fn require_memory_content(args: &Value, key: &str) -> Result<MemoryContent> {
	require_string_arg(args, key)
		.and_then(|raw| MemoryContent::try_new(&raw))
		.map_err(|e| Error::Chat(format!("tool argument {key}: {e}")))
}

// --- Tools ---

fn get_current_time() -> Result<String> {
	Ok(chrono::Utc::now().to_rfc3339())
}

/// Resolves a validated relative path against the workspace. The path itself
/// was confined at argument-parse time; this only joins the base.
fn resolve_in_workspace(ctx: &ToolContext, relative: &RelativePath) -> Result<SafePath> {
	filesystem::safe_path(ctx.workspace.as_ref().as_str(), relative.as_str())
}

/// Resolves a path against the conversation workspace where attachments live.
/// `view_image` falls back to it when the tool workspace is an artifact folder
/// and the relative path (e.g. `attachments/<id>.jpg`) is not an artifact file.
fn resolve_in_attachments(ctx: &ToolContext, relative: &RelativePath) -> Result<SafePath> {
	filesystem::safe_path(ctx.attachments.as_str(), relative.as_str())
}

fn list_files(ctx: &ToolContext, relative: Option<RelativePath>) -> Result<String> {
	let base = resolve_in_workspace(ctx, relative.as_ref().unwrap_or(&RelativePath::root()))?;
	let label = relative.as_ref().map(|p| p.as_str()).filter(|s| !s.is_empty()).unwrap_or(".");

	let mut entries = Vec::new();
	let mut stack = vec![base];
	while let Some(dir) = stack.pop() {
		let read = fs::read_dir(dir.as_str())
			.map_err(|e| Error::Chat(format!("cannot list {label}: {e}")))?;
		for entry in read {
			let entry = entry.map_err(|e| Error::Chat(format!("cannot list: {e}")))?;
			let path = entry.path();
			let name = path
				.strip_prefix(ctx.workspace.as_str())
				.map(|p| p.to_string_lossy().to_string())
				.unwrap_or_else(|_| path.to_string_lossy().to_string());
			if path.is_dir() {
				entries.push(format!("{name}/"));
				stack.push(SafePath::new(&path.to_string_lossy())?);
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

fn read_file(ctx: &ToolContext, relative: RelativePath) -> Result<String> {
	let path = resolve_in_workspace(ctx, &relative)?;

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

fn write_file(ctx: &ToolContext, relative: RelativePath, content: &str) -> Result<String> {
	if content.len() > WRITE_MAX_BYTES {
		return Err(Error::Chat(format!(
			"content is {} bytes, over the {WRITE_MAX_BYTES}-byte write limit",
			content.len()
		)));
	}

	let path = resolve_in_workspace(ctx, &relative)?;

	if let Some(parent) = filesystem::parent_dir(&path) {
		filesystem::create_dir(&parent)
			.map_err(|e| Error::Chat(format!("cannot create parent of {relative}: {e}")))?;
	}

	// reuse the app's 0600 file writer via a SafePath on the resolved path
	filesystem::write_file(&path, content.as_bytes())
		.map_err(|e| Error::Chat(format!("cannot write {relative}: {e}")))?;

	Ok(format!("wrote {relative} ({} bytes)", content.len()))
}

/// Replaces an exact string in an existing workspace file. The file and
/// `old_string` must exist; without `replace_all` the match must be unique.
/// The resulting file obeys the same byte cap and 0600 permission as
/// `write_file`.
fn edit_file(
	ctx: &ToolContext,
	relative: RelativePath,
	old_string: &str,
	new_string: &str,
	replace_all: ReplaceAll,
) -> Result<String> {
	if old_string.is_empty() {
		return Err(Error::Chat("old_string must not be empty".to_string()));
	}

	let path = resolve_in_workspace(ctx, &relative)?;

	if !filesystem::check_path_exists(&path) {
		return Err(Error::Chat(format!("{relative} does not exist")));
	}

	let content = filesystem::read_utf8_file(&path, WRITE_MAX_BYTES as u64)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;

	let matches = content.matches(old_string).count();
	if matches == 0 {
		return Err(Error::Chat(format!("old_string not found in {relative}")));
	}
	if matches > 1 && !replace_all.value() {
		return Err(Error::Chat(format!(
			"old_string matches {matches} times in {relative}; make it unique or set replace_all"
		)));
	}

	let updated = if replace_all.value() {
		content.replace(old_string, new_string)
	} else {
		content.replacen(old_string, new_string, 1)
	};

	if updated.len() > WRITE_MAX_BYTES {
		return Err(Error::Chat(format!(
			"edited content is {} bytes, over the {WRITE_MAX_BYTES}-byte write limit",
			updated.len()
		)));
	}

	filesystem::write_file(&path, updated.as_bytes())
		.map_err(|e| Error::Chat(format!("cannot write {relative}: {e}")))?;

	Ok(format!("edited {relative} ({} bytes)", updated.len()))
}

/// Reads one memory file in full, by its validated path. The counterpart to
/// `save_memory`: the prompt only carries profile + index, so the agent
/// pulls details on demand.
fn read_memory(memories: &SafePath, path: MemoryPath) -> Result<String> {
	let file = memories::read_memory_file(memories, path)?;
	Ok(format!("### {}\n\n{}", file.path, file.content))
}

/// Saves a memory file under the account's memory tree (not the
/// conversation workspace): durable knowledge that survives the chat.
fn save_memory(memories: &SafePath, path: MemoryPath, content: MemoryContent) -> Result<String> {
	let file = memories::write_memory_file(memories, path, content)?;
	Ok(format!("saved memory {} ({} bytes)", file.path, file.content.len()))
}

/// Removes one memory file, at the user's request: forgetting.
fn delete_memory(memories: &SafePath, path: MemoryPath) -> Result<String> {
	let deleted = path.clone();
	memories::delete_memory_file(memories, path)?;
	Ok(format!("deleted memory {deleted}"))
}

/// Reads an image file from the workspace and returns it as an image part
/// the model can see. Only bytes that sniff to a known media type are
/// accepted; text files should go through `read_file`.
fn view_image(ctx: &ToolContext, relative: RelativePath) -> Result<ToolOutput> {
	let path = resolve_in_workspace(ctx, &relative)?;
	let path = if filesystem::check_path_exists(&path) {
		path
	} else {
		resolve_in_attachments(ctx, &relative)?
	};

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

/// Renders a workspace page to a PNG the model can see, using the local
/// headless browser (`chrome-headless-shell`, Ladybird fallback). The page
/// must be an existing regular file; the default is `index.html`. In an
/// artifact chat the tool workspace is the artifact folder, so this renders
/// the design preview.
fn render_preview(
	ctx: &ToolContext,
	page: Option<RelativePath>,
	width: ScreenshotWidth,
	height: ScreenshotHeight,
) -> Result<ToolOutput> {
	let relative = match page {
		Some(path) if !path.as_str().is_empty() => path,
		_ => filesystem::validate_relative("index.html")
			.map_err(|e| Error::Chat(format!("default preview page: {e}")))?,
	};
	let path = resolve_in_workspace(ctx, &relative)?;

	if !filesystem::check_path_exists(&path) {
		return Err(Error::Chat(format!("{relative} does not exist")));
	}
	filesystem::regular_file_metadata(&path)
		.map_err(|e| Error::Chat(format!("cannot render {relative}: {e}")))?;

	let shot = screenshot::capture(&path, width, height)?;

	Ok(ToolOutput::Image {
		media_type: MediaType::Png,
		data: shot.png,
		note: format!("screenshot of {relative} ({}x{})", width.value(), height.value()),
	})
}

/// Shares a workspace file with the user as a file card in the chat. The
/// card is rendered by the frontend from the tool call itself (path +
/// conversation), so the result is a void confirmation: no URL or metadata
/// for the model to echo into its reply. Bytes are served on request by the
/// workspace-file route, never to the model.
fn share_file(ctx: &ToolContext, relative: RelativePath) -> Result<ToolOutput> {
	let path = resolve_in_workspace(ctx, &relative)?;

	if !filesystem::check_path_exists(&path) {
		return Err(Error::Chat(format!("{relative} does not exist")));
	}

	let size = filesystem::file_size(&path)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;
	if size > SHARE_MAX_BYTES as u64 {
		return Err(Error::Chat(format!(
			"{relative} is {size} bytes, over the {SHARE_MAX_BYTES}-byte share limit"
		)));
	}

	let name = relative.as_str();
	let filename = name.rsplit('/').next().unwrap_or(name);

	// void URL-wise: the card is rendered from the tool call; the model only
	// needs to know it succeeded and what was shared
	Ok(ToolOutput::Text(format!("shared {filename} with the user as a file card in the chat")))
}

#[cfg(test)]
#[path = "chat_tools.test.rs"]
mod test;
