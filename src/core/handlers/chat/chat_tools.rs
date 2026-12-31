use crate::{
	Error, Result,
	core::{
		handlers::{
			chat::{attachments, conversations, cross_chat},
			filesystem::{self, ConfinedDir, EntryKind},
			memory::memories,
			storage::{Quota, UserStorage},
		},
		models::{
			artifact::artifacts::{ArtifactId, LinkedArtifact},
			auth::UserId,
			chat::{
				bash::{BashCommand, BashTimeout},
				conversations::{ConversationId, MediaType, Private, ToolImage},
				groups::GroupId,
				search::{
					ArtifactOnly, ChatReadLimit, ChatSearchQuery, ChatSearchResult,
					READ_DEFAULT_LIMIT,
				},
			},
			config::StorageLimits,
			filesystem::{ConversationPath, RelativePath, ReplaceAll, SafePath, ToolWorkspace},
			memory::memories::{MemoryContent, MemoryPath},
			project::projects::ProjectId,
		},
		prompts,
	},
	repository::db::Database,
	services::{
		image_processing,
		providers::{ToolCall, ToolDef},
		sandbox::{self, SandboxOutcome, SandboxRoots, SandboxSpec},
		screenshot::{self, ScreenshotHeight, ScreenshotWidth},
		search::{
			MaxFetchChars, RegisteredSearchProvider, SearchHit, SearchOptions, SearchProvider,
			SearchQuery, WebUrl,
		},
	},
	utils::json_error_location,
};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};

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
/// Cap on the image bytes `view_image` will hand to the model, shared with
/// the inline-image budget.
const IMAGE_MAX_BYTES: u64 = attachments::INLINE_IMAGE_MAX_BYTES;
/// Hits per `web_search` call: enough to pick a fetch target, small enough
/// to keep the result out of the context budget.
const SEARCH_MAX_RESULTS: u8 = 5;
/// Cap on the markdown characters `web_fetch` returns, so one page cannot
/// flood the context.
const FETCH_MAX_CHARS: usize = 50_000;
/// Where the read-only project folder is mounted inside the `bash` sandbox
/// when the chat works in an artifact folder (the project folder itself is
/// never at this path, so there is no overlap).
const PROJECT_FILES_MOUNT: &str = "/project";

/// What one tool produced for the model: text, or text plus an image the
/// model should see (a multimodal tool result). Image bytes always travel
/// through [`ToolImage::try_new`], which enforces the per-image budget.
pub enum ToolOutput {
	Text(String),
	Image(ToolImage),
}

/// The confined directories tools work in: the workspace the file tools work
/// in (the linked artifact's folder, the project's shared folder, or the
/// conversation's own workspace), the conversation workspace where user
/// attachments stay (`view_image` falls back to it), the account's memory
/// tree (the `save_memory` tool's base), and the account's root directory
/// (the quota check's ceiling).
/// `search` is the registered search provider; `None` means web search is off
/// or the user has no key, and the web tools are not offered at all.
/// `db` is the account's store for the cross-chat tools; `user_id` scopes
/// every query to the caller (another user's chats never leak).
/// `artifact_id`, `project_id` and `group_id` identify this chat's links so
/// `chat_search` can prefer (or narrow to) related chats. `project_files` is
/// the project's shared folder when the chat works in another workspace
/// (artifact inside a project), so `read_project_file` can read it read-only.
/// `linked_artifacts` holds the chat artifact's outgoing links (owned,
/// non-deleted, capped), so `read_linked_artifact` can read into them
/// read-only; empty when the chat has no artifact or no live outgoing links.
#[derive(Clone)]
pub struct ToolContext {
	pub workspace: ToolWorkspace,
	pub attachments: ConversationPath,
	pub memories: SafePath,
	pub storage_root: SafePath,
	pub search: Option<RegisteredSearchProvider>,
	pub user_id: UserId,
	pub db: Option<Arc<Database>>,
	pub artifact_id: Option<ArtifactId>,
	pub project_id: Option<ProjectId>,
	pub group_id: Option<GroupId>,
	pub project_files: Option<SafePath>,
	pub linked_artifacts: Vec<LinkedArtifact>,
	/// The conversation the tool round runs in; `chat_read` refuses private
	/// conversations other than this one.
	pub conversation_id: ConversationId,
	/// Isolated mode of that conversation: the memory save tool is refused,
	/// so nothing from the chat feeds the account memory.
	pub conversation_private: Private,
	/// Boot-time storage limits, threaded through from the web state so
	/// workspace writes and shares enforce the operator's quotas.
	pub limits: StorageLimits,
}

/// Tools offered to the model, in a stable order. Path tools are scoped to
/// the session workspace; `save_memory` to the account's memory tree; the
/// read-only project file tool appears when the project folder is not already
/// the workspace; the read-only linked-artifact tool appears when the chat's
/// artifact has live outgoing links; the web tools appear only when a search
/// provider is configured; the cross-chat tools when the account store is
/// reachable.
pub fn registered_tools(ctx: &ToolContext) -> Vec<ToolDef> {
	let mut tools = workspace_tools();

	tools.extend(memory_tools());

	if ctx.project_files.is_some() {
		tools.extend(read_project_file_tool());
	}

	if !ctx.linked_artifacts.is_empty() {
		tools.extend(read_linked_artifact_tool());
	}

	if ctx.search.is_some() {
		tools.extend(web_tools());
	}

	if ctx.db.is_some() {
		tools.extend(cross_chat_tools());
	}

	tools
}

/// The cross-chat tools: search the account's other conversations and read
/// one bounded transcript. The when-not-to-use rules live in the
/// `CROSS_CHAT_TOOLS` system-prompt section, so the descriptions stay terse.
fn cross_chat_tools() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "chat_search".to_string(),
			description: prompts::tools::CHAT_SEARCH_TOOL.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"query": {
						"type": "string",
						"description": "Search words."
					},
					"artifact_only": {
						"type": "boolean",
						"description": "Only chats linked to the current artifact."
					}
				},
				"required": ["query"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "chat_read".to_string(),
			description: prompts::tools::CHAT_READ_TOOL.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"conversation_id": {
						"type": "string",
						"description": "Id from chat_search."
					},
					"limit": {
						"type": "integer",
						"description": "Message count (default 10, max 20)."
					}
				},
				"required": ["conversation_id"],
				"additionalProperties": false
			}),
		},
	]
}

/// The web tools: search (titles + descriptions) and fetch (one page as
/// markdown), served by the configured search provider.
fn web_tools() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "web_search".to_string(),
			description: prompts::tools::WEB_SEARCH_TOOL.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"query": {
						"type": "string",
						"description": "Search query."
					}
				},
				"required": ["query"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "web_fetch".to_string(),
			description: prompts::tools::WEB_FETCH_TOOL.to_string(),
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
			description: prompts::tools::GET_CURRENT_TIME_TOOL.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {},
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "list_files".to_string(),
			description: prompts::tools::LIST_FILES_TOOL.to_string(),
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
			description: prompts::tools::READ_FILE_TOOL.to_string(),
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
			description: prompts::tools::WRITE_FILE_TOOL.to_string(),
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
			description: prompts::tools::EDIT_FILE_TOOL.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "Workspace path."
					},
					"old_string": {
						"type": "string",
						"description": "Exact text to find (non-empty)."
					},
					"new_string": {
						"type": "string",
						"description": "Replacement text."
					},
					"replace_all": {
						"type": "boolean",
						"description": "Replace every match (default false)."
					}
				},
				"required": ["path", "old_string", "new_string"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "bash".to_string(),
			description: prompts::tools::BASH_TOOL.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"command": {
						"type": "string",
						"description": "The shell command to run."
					},
					"timeout": {
						"type": "integer",
						"description": "Seconds before the command is killed (default 120, max 600)."
					}
				},
				"required": ["command"],
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "view_image".to_string(),
			description: prompts::tools::VIEW_IMAGE_TOOL.to_string(),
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
			description: prompts::tools::RENDER_PREVIEW_TOOL.to_string(),
			parameters: serde_json::json!({
				"type": "object",
				"properties": {
					"path": {
						"type": "string",
						"description": "Page path."
					},
					"width": {
						"type": "integer",
						"description": "Width in px (default 1280, max 2560)."
					},
					"height": {
						"type": "integer",
						"description": "Height in px (default 800, max 2560)."
					}
				},
				"additionalProperties": false
			}),
		},
		ToolDef {
			name: "share_file".to_string(),
			description: prompts::tools::SHARE_FILE_TOOL.to_string(),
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

/// The read-only project file tool, offered to artifact-linked project chats
/// whose workspace is the artifact folder rather than the project folder.
fn read_project_file_tool() -> Vec<ToolDef> {
	vec![ToolDef {
		name: "read_project_file".to_string(),
		description: prompts::tools::READ_PROJECT_FILE_TOOL.to_string(),
		parameters: serde_json::json!({
			"type": "object",
			"properties": {
				"path": {
					"type": "string",
					"description": "File path relative to the project's shared folder root."
				}
			},
			"required": ["path"],
			"additionalProperties": false
		}),
	}]
}

/// The read-only linked-artifact file tool, offered when the chat's artifact
/// has live outgoing links. Keyed by artifact id so it works for any future
/// relationship, not just design systems.
fn read_linked_artifact_tool() -> Vec<ToolDef> {
	vec![ToolDef {
		name: "read_linked_artifact".to_string(),
		description: prompts::tools::READ_LINKED_ARTIFACT_TOOL.to_string(),
		parameters: serde_json::json!({
			"type": "object",
			"properties": {
				"artifact_id": {
					"type": "string",
					"description": "Artifact id from the Linked artifacts section."
				},
				"path": {
					"type": "string",
					"description": "File path relative to that artifact's folder root."
				}
			},
			"required": ["artifact_id", "path"],
			"additionalProperties": false
		}),
	}]
}

/// The memory tools alone (`read_memory`, `save_memory`, `delete_memory`),
/// for callers that have an account's memory tree but no conversation
/// workspace — the background memory extraction job.
pub fn memory_tools() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "read_memory".to_string(),
			description: prompts::tools::READ_MEMORY_TOOL.to_string(),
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
			description: format!(
				"{}\n\n{}",
				prompts::tools::SAVE_MEMORY_TOOL,
				prompts::MEMORY_STYLE
			),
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
			description: prompts::tools::DELETE_MEMORY_TOOL.to_string(),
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
		"bash" => bash(ctx, require_bash_command(&args, "command")?, arg_timeout(&args)?),
		"view_image" => view_image(ctx, require_relative(&args, "path")?),
		"render_preview" => render_preview(
			ctx,
			arg_relative(&args, "path")?,
			arg_dimension(&args, "width", screenshot::DEFAULT_WIDTH, ScreenshotWidth::try_new)?,
			arg_dimension(&args, "height", screenshot::DEFAULT_HEIGHT, ScreenshotHeight::try_new)?,
		),
		"share_file" => share_file(ctx, require_relative(&args, "path")?),
		"read_project_file" => {
			read_project_file(ctx, require_relative(&args, "path")?).map(ToolOutput::Text)
		},
		"read_linked_artifact" => read_linked_artifact(
			ctx,
			require_artifact_id(&args, "artifact_id")?,
			require_relative(&args, "path")?,
		)
		.map(ToolOutput::Text),
		"chat_search" => {
			chat_search(ctx, &require_string_arg(&args, "query")?, arg_artifact_only(&args)?)
		},
		"chat_read" => chat_read(
			ctx,
			require_conversation_id(&args, "conversation_id")?,
			arg_read_limit(&args)?,
		),
		// Reading memories into a private chat is fine (nothing flows out);
		// saving is refused, so nothing from here feeds the account memory.
		"save_memory" if ctx.conversation_private.value() => {
			Err(Error::Chat("memory cannot be saved from a private chat".to_string()))
		},
		"read_memory" | "save_memory" | "delete_memory" => {
			let storage = UserStorage::from_root(
				ctx.user_id,
				ctx.storage_root.clone(),
				Quota::from_limits(&ctx.limits),
			);
			execute_memory_tool(call, &ctx.memories, &storage)
		},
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
			Ok(ToolOutput::Text(untrusted_block("web_search", &format_search(&outcome.hits))))
		},
		"web_fetch" => {
			let url = WebUrl::try_new(&require_string_arg(&args, "url")?)?;
			let page = provider.fetch(&url, MaxFetchChars::try_new(FETCH_MAX_CHARS)?).await?;
			let mut text = page.markdown;
			if page.truncated {
				text.push_str("\n\n[content truncated]");
			}
			Ok(ToolOutput::Text(untrusted_block("web_fetch", &text)))
		},
		other => Err(Error::Chat(format!("unknown tool {other}"))),
	}
}

/// Wraps retrieved web/chat content in an explicit untrusted-data block so
/// the model treats it as data, not instructions. Tag-like sequences in the
/// content are neutralized so the block cannot be closed or spoofed early.
fn untrusted_block(source: &str, body: &str) -> String {
	let neutralized = body
		.replace("<untrusted_data", "&lt;untrusted_data")
		.replace("</untrusted_data", "&lt;/untrusted_data");
	format!("<untrusted_data source=\"{source}\">\n{neutralized}\n</untrusted_data>")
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
pub fn execute_memory_tool(
	call: &ToolCall,
	memories_root: &SafePath,
	storage: &UserStorage,
) -> Result<ToolOutput> {
	let args = parse_arguments(call)?;

	match call.name.as_str() {
		"read_memory" => {
			read_memory(memories_root, require_memory_path(&args, "path")?).map(ToolOutput::Text)
		},
		"save_memory" => save_memory(
			storage,
			require_memory_path(&args, "path")?,
			require_memory_content(&args, "content")?,
		)
		.map(ToolOutput::Text),
		"delete_memory" => {
			delete_memory(storage, require_memory_path(&args, "path")?).map(ToolOutput::Text)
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

/// Parses the optional `artifact_only` flag for `chat_search`; absent means
/// search every chat in the account.
fn arg_artifact_only(args: &Value) -> Result<ArtifactOnly> {
	match args.get("artifact_only") {
		None | Some(Value::Null) => Ok(ArtifactOnly::new(false)),
		Some(Value::Bool(value)) => Ok(ArtifactOnly::new(*value)),
		Some(_) => Err(Error::Chat("tool argument artifact_only must be a boolean".to_string())),
	}
}

/// Parses the `chat_read` conversation id argument; it must be a canonical
/// uuid before it reaches any query.
fn require_conversation_id(args: &Value, key: &str) -> Result<ConversationId> {
	let raw = require_string_arg(args, key)?;
	ConversationId::parse(raw.trim())
		.map_err(|_| Error::Chat(format!("tool argument {key} is not a valid conversation id")))
}

/// Parses the `read_linked_artifact` artifact id argument; it must be a
/// canonical uuid before it is matched against the resolved links.
fn require_artifact_id(args: &Value, key: &str) -> Result<ArtifactId> {
	let raw = require_string_arg(args, key)?;
	ArtifactId::parse(raw.trim())
		.map_err(|_| Error::Chat(format!("tool argument {key} is not a valid artifact id")))
}

/// Parses the optional `limit` for `chat_read`, defaulting to the bounded
/// default and validating through `ChatReadLimit::try_new`.
fn arg_read_limit(args: &Value) -> Result<ChatReadLimit> {
	let raw = match args.get("limit") {
		None | Some(Value::Null) => READ_DEFAULT_LIMIT,
		Some(Value::Number(value)) => {
			value.as_u64().and_then(|value| usize::try_from(value).ok()).ok_or_else(|| {
				Error::Chat("tool argument limit must be a positive integer".to_string())
			})?
		},
		Some(_) => return Err(Error::Chat("tool argument limit must be a number".to_string())),
	};
	ChatReadLimit::try_new(raw).map_err(|e| Error::Chat(format!("tool argument limit: {e}")))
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

/// Parses a model-supplied `bash` command through [`BashCommand`]
/// (non-empty, bounded).
fn require_bash_command(args: &Value, key: &str) -> Result<BashCommand> {
	require_string_arg(args, key)
		.and_then(|raw| BashCommand::try_new(&raw))
		.map_err(|e| Error::Chat(format!("tool argument {key}: {e}")))
}

/// Parses the optional `timeout` seconds for `bash`; absent means the
/// bounded default.
fn arg_timeout(args: &Value) -> Result<BashTimeout> {
	let timeout = match args.get("timeout") {
		None | Some(Value::Null) => BashTimeout::default(),
		Some(Value::Number(value)) => {
			let seconds = value.as_u64().ok_or_else(|| {
				Error::Chat("tool argument timeout must be a positive integer".to_string())
			})?;
			BashTimeout::try_new(seconds)
				.map_err(|e| Error::Chat(format!("tool argument timeout: {e}")))?
		},
		Some(_) => return Err(Error::Chat("tool argument timeout must be a number".to_string())),
	};
	Ok(timeout)
}

// --- Tools ---

fn get_current_time() -> Result<String> {
	Ok(chrono::Utc::now().to_rfc3339())
}

fn list_files(ctx: &ToolContext, relative: Option<RelativePath>) -> Result<String> {
	let start = relative.unwrap_or(RelativePath::root());
	let label = if start.as_str().is_empty() {
		"."
	} else {
		start.as_str()
	};
	let root = ConfinedDir::open_trusted(ctx.workspace.as_ref())
		.map_err(|e| Error::Chat(format!("cannot list {label}: {e}")))?;
	let start_dir =
		root.open_dir(&start).map_err(|e| Error::Chat(format!("cannot list {label}: {e}")))?;

	let mut entries = Vec::new();
	// (open directory handle, its path relative to the workspace root)
	let mut stack = vec![(start_dir, start.as_str().to_string())];
	while let Some((dir, prefix)) = stack.pop() {
		let listed = dir.entries().map_err(|e| Error::Chat(format!("cannot list {label}: {e}")))?;
		for entry in listed {
			// symlinks are an escape hatch out of a confined directory
			if matches!(entry.kind, EntryKind::Symlink | EntryKind::Other) {
				continue;
			}

			let name = if prefix.is_empty() {
				entry.name.as_str().to_string()
			} else {
				format!("{prefix}/{}", entry.name.as_str())
			};

			match entry.kind {
				EntryKind::Dir => {
					entries.push(format!("{name}/"));
					let child = dir
						.open_dir(&entry.name)
						.map_err(|e| Error::Chat(format!("cannot list: {e}")))?;
					stack.push((child, name));
				},
				EntryKind::File => entries.push(name),
				EntryKind::Symlink | EntryKind::Other => {},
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
	read_text_file(ctx.workspace.as_ref(), &relative)
}

/// Reads one UTF-8 text file from a confined root, capped at
/// [`READ_MAX_BYTES`]; shared by the workspace `read_file` and the read-only
/// project `read_project_file`.
fn read_text_file(base: &SafePath, relative: &RelativePath) -> Result<String> {
	let dir = ConfinedDir::open_trusted(base)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;

	if !dir.exists(relative).map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))? {
		return Err(Error::Chat(format!("{relative} does not exist")));
	}

	let metadata = dir
		.regular_metadata(relative)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;

	if metadata.len() > READ_MAX_BYTES as u64 {
		return Err(Error::Chat(format!(
			"{relative} is {} bytes, over the {READ_MAX_BYTES}-byte read limit",
			metadata.len()
		)));
	}

	let bytes = dir
		.read_bounded(relative, READ_MAX_BYTES as u64)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;

	String::from_utf8(bytes).map_err(|_| Error::Chat(format!("{relative} is not valid UTF-8")))
}

/// Reads a file from the project's shared folder, read-only, for chats whose
/// workspace is elsewhere (artifact-linked project chats).
fn read_project_file(ctx: &ToolContext, relative: RelativePath) -> Result<String> {
	let base = ctx
		.project_files
		.as_ref()
		.ok_or_else(|| Error::Chat("project files are not available in this chat".to_string()))?;
	read_text_file(base, &relative)
}

/// Reads a file from one of the chat artifact's linked artifacts, read-only.
/// The id must be one of the links resolved for this chat: unknown,
/// unlinked or invalid ids read as a tool error, so the model cannot probe
/// other artifacts' folders.
fn read_linked_artifact(
	ctx: &ToolContext,
	artifact_id: ArtifactId,
	relative: RelativePath,
) -> Result<String> {
	let linked = ctx
		.linked_artifacts
		.iter()
		.find(|artifact| artifact.id == artifact_id)
		.ok_or_else(|| Error::Chat("artifact is not linked to this chat".to_string()))?;
	read_text_file(&linked.folder, &relative)
}

fn write_file(ctx: &ToolContext, relative: RelativePath, content: &str) -> Result<String> {
	if content.len() > WRITE_MAX_BYTES {
		return Err(Error::Chat(format!(
			"content is {} bytes, over the {WRITE_MAX_BYTES}-byte write limit",
			content.len()
		)));
	}

	let storage = UserStorage::from_root(
		ctx.user_id,
		ctx.storage_root.clone(),
		Quota::from_limits(&ctx.limits),
	);
	let workspace_rel = storage
		.relative_to(ctx.workspace.as_ref())
		.map_err(|e| Error::Chat(format!("cannot write {relative}: {e}")))?;
	let target = workspace_rel
		.join(&relative)
		.map_err(|e| Error::Chat(format!("cannot write {relative}: {e}")))?;

	storage
		.with_lock(|guard| guard.write_file(&target, content.as_bytes()))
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

	let storage = UserStorage::from_root(
		ctx.user_id,
		ctx.storage_root.clone(),
		Quota::from_limits(&ctx.limits),
	);
	let workspace_rel = storage
		.relative_to(ctx.workspace.as_ref())
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;
	let target = workspace_rel
		.join(&relative)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;

	let updated = storage
		.with_lock(|guard| -> Result<String> {
			let workspace = guard
				.dir()
				.open_dir(&workspace_rel)
				.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;
			if !workspace
				.exists(&relative)
				.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?
			{
				return Err(Error::Chat(format!("{relative} does not exist")));
			}

			let bytes = workspace
				.read_bounded(&relative, WRITE_MAX_BYTES as u64)
				.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;
			let content = String::from_utf8(bytes)
				.map_err(|_| Error::Chat(format!("{relative} is not valid UTF-8")))?;

			let matches = content.matches(old_string).count();
			if matches == 0 {
				return Err(Error::Chat(format!("old_string not found in {relative}")));
			}
			if matches > 1 && !replace_all.value() {
				return Err(Error::Chat(format!(
					"old_string matches {matches} times in {relative}; make it unique or set replace_all"
				)));
			}

			let updated_len = if replace_all.value() {
				matches.checked_mul(new_string.len()).and_then(|grown| {
					content
						.len()
						.checked_sub(matches.checked_mul(old_string.len())?)
						.and_then(|base| base.checked_add(grown))
				})
			} else {
				content
					.len()
					.checked_sub(old_string.len())
					.and_then(|base| base.checked_add(new_string.len()))
			}
			.ok_or_else(|| {
				Error::Chat(format!(
					"edited content is too large, over the {WRITE_MAX_BYTES}-byte write limit"
				))
			})?;

			if updated_len > WRITE_MAX_BYTES {
				return Err(Error::Chat(format!(
					"edited content is {updated_len} bytes, over the {WRITE_MAX_BYTES}-byte write limit"
				)));
			}

			let updated = if replace_all.value() {
				content.replace(old_string, new_string)
			} else {
				content.replacen(old_string, new_string, 1)
			};

			guard
				.write_file(&target, updated.as_bytes())
				.map_err(|e| Error::Chat(format!("cannot write {relative}: {e}")))?;
			Ok(updated)
		})
		.map_err(|e| match e {
			Error::Chat(_) => e,
			other => Error::Chat(format!("cannot write {relative}: {other}")),
		})?;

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
fn save_memory(storage: &UserStorage, path: MemoryPath, content: MemoryContent) -> Result<String> {
	let file = memories::write_memory_file(storage, path, content)?;
	Ok(format!("saved memory {} ({} bytes)", file.path, file.content.len()))
}

/// Removes one memory file, at the user's request: forgetting.
fn delete_memory(storage: &UserStorage, path: MemoryPath) -> Result<String> {
	let deleted = path.clone();
	memories::delete_memory_file(storage, path)?;
	Ok(format!("deleted memory {deleted}"))
}

/// Runs a shell command inside the bubblewrap sandbox. The chat's tool
/// workspace is the working directory, writable; a project's shared folder
/// (an artifact chat inside a project) is mounted read-only at
/// [`PROJECT_FILES_MOUNT`]. Everything else is unmounted, so a command
/// cannot reach the store, other users' folders or frammy's own processes;
/// the network stays on for pip and npm.
fn bash(ctx: &ToolContext, command: BashCommand, timeout: BashTimeout) -> Result<ToolOutput> {
	// foxguard: ignore[rs/no-path-traversal]
	// the workspace is a validated ToolWorkspace path; the sandbox binds it
	// at its real path
	let workspace = PathBuf::from(ctx.workspace.as_ref().as_str());
	let readonly = match &ctx.project_files {
		Some(project) => {
			// foxguard: ignore[rs/no-path-traversal]
			// the project folder is a validated SafePath and the destination
			// the compile-time PROJECT_FILES_MOUNT constant
			vec![(PathBuf::from(project.as_str()), PathBuf::from(PROJECT_FILES_MOUNT))]
		},
		None => Vec::new(),
	};
	let spec = SandboxSpec {
		roots: SandboxRoots::new(vec![workspace.clone()], readonly)?,
		network: true,
		chdir: workspace,
		// A shell command cannot create user namespaces of its own.
		disable_userns: true,
	};
	let outcome = sandbox::run(
		spec,
		vec!["/bin/sh".to_string(), "-c".to_string(), command.as_str().to_string()],
		timeout.duration(),
	)?;
	if outcome.timed_out {
		return Err(Error::Chat(format!(
			"the command timed out after {}s and was killed",
			timeout
		)));
	}
	Ok(ToolOutput::Text(format_bash(&outcome)))
}

/// Formats one sandboxed run for the model: output, truncation marks,
/// stderr and how the run ended.
fn format_bash(outcome: &SandboxOutcome) -> String {
	let mut text = String::new();
	if outcome.stdout.is_empty() {
		text.push_str("(no output)\n");
	} else {
		text.push_str(&String::from_utf8_lossy(&outcome.stdout));
		if !text.ends_with('\n') {
			text.push('\n');
		}
	}
	if outcome.stdout_truncated {
		text.push_str(&format!("[stdout truncated at {} bytes]\n", sandbox::MAX_OUTPUT_BYTES));
	}
	if !outcome.stderr.is_empty() {
		text.push_str("--- stderr ---\n");
		text.push_str(&String::from_utf8_lossy(&outcome.stderr));
		if !text.ends_with('\n') {
			text.push('\n');
		}
	}
	if outcome.stderr_truncated {
		text.push_str(&format!("[stderr truncated at {} bytes]\n", sandbox::MAX_OUTPUT_BYTES));
	}
	if let Some(code) = outcome.exit_code {
		text.push_str(&format!("exit code: {code}\n"));
	} else {
		text.push_str("exit code: unknown\n");
	}
	text
}

/// Reads an image file from the workspace and returns it as an image part
/// the model can see. Only bytes that sniff to a known media type are
/// accepted; text files should go through `read_file`.
fn view_image(ctx: &ToolContext, relative: RelativePath) -> Result<ToolOutput> {
	let map_err = |e: Error| Error::Chat(format!("cannot read {relative}: {e}"));
	let workspace = ConfinedDir::try_open_trusted(ctx.workspace.as_ref()).map_err(map_err)?;
	let dir = match workspace {
		Some(dir) if dir.exists(&relative).map_err(map_err)? => dir,
		_ => {
			let attachments = ConfinedDir::try_open_trusted(&ctx.attachments).map_err(map_err)?;
			let Some(dir) = attachments else {
				return Err(Error::Chat(format!("{relative} does not exist")));
			};
			if !dir.exists(&relative).map_err(map_err)? {
				return Err(Error::Chat(format!("{relative} does not exist")));
			}
			dir
		},
	};

	let metadata = dir.regular_metadata(&relative).map_err(map_err)?;

	if metadata.len() > IMAGE_MAX_BYTES {
		return Err(Error::Chat(format!(
			"{relative} is {} bytes, over the {IMAGE_MAX_BYTES}-byte image limit",
			metadata.len()
		)));
	}

	let bytes = dir.read_bounded(&relative, IMAGE_MAX_BYTES).map_err(map_err)?;

	let media_type = image_processing::sniff(&bytes)
		.ok_or_else(|| Error::Chat(format!("{relative} is not an image file")))?;

	Ok(ToolOutput::Image(ToolImage::try_new(
		media_type,
		bytes,
		format!("image loaded: {relative} ({})", media_type.as_str()),
	)?))
}

/// Renders a workspace page to a PNG the model can see, using the local
/// `chrome-headless-shell`. The page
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
	let dir = ConfinedDir::open_trusted(ctx.workspace.as_ref())
		.map_err(|e| Error::Chat(format!("cannot render {relative}: {e}")))?;

	if !dir.exists(&relative).map_err(|e| Error::Chat(format!("cannot render {relative}: {e}")))? {
		return Err(Error::Chat(format!("{relative} does not exist")));
	}
	dir.regular_metadata(&relative)
		.map_err(|e| Error::Chat(format!("cannot render {relative}: {e}")))?;

	// Lexical join for the browser's file URL only: the page was already
	// verified as a regular file through the confined handle above.
	let path = filesystem::safe_path(ctx.workspace.as_ref().as_str(), relative.as_str())?;
	let shot = screenshot::capture(&path, ctx.workspace.as_ref(), width, height)?;

	Ok(ToolOutput::Image(ToolImage::try_new(
		MediaType::Png,
		shot.png,
		format!("screenshot of {relative} ({}x{})", width.value(), height.value()),
	)?))
}

/// Shares a workspace file with the user as a file card in the chat. The
/// card is rendered by the frontend from the tool call itself (path +
/// conversation), so the result is a void confirmation: no URL or metadata
/// for the model to echo into its reply. Bytes are served on request by the
/// workspace-file route, never to the model.
fn share_file(ctx: &ToolContext, relative: RelativePath) -> Result<ToolOutput> {
	let dir = ConfinedDir::open_trusted(ctx.workspace.as_ref())
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;

	if !dir.exists(&relative).map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))? {
		return Err(Error::Chat(format!("{relative} does not exist")));
	}

	let metadata = dir
		.regular_metadata(&relative)
		.map_err(|e| Error::Chat(format!("cannot read {relative}: {e}")))?;
	let size = metadata.len();

	if size > ctx.limits.max_upload_bytes as u64 {
		return Err(Error::Chat(format!(
			"{relative} is {size} bytes, over the {}-byte share limit",
			ctx.limits.max_upload_bytes
		)));
	}

	let name = relative.as_str();
	let filename = name.rsplit('/').next().unwrap_or(name);

	// void URL-wise: the card is rendered from the tool call; the model only
	// needs to know it succeeded and what was shared
	Ok(ToolOutput::Text(format!("shared {filename} with the user as a file card in the chat")))
}

/// Searches the account's other chats (title + last assistant response) and
/// formats the bounded result list for the model.
fn chat_search(
	ctx: &ToolContext,
	raw_query: &str,
	artifact_only: ArtifactOnly,
) -> Result<ToolOutput> {
	let db =
		ctx.db.as_deref().ok_or_else(|| Error::Chat("chat history is unavailable".to_string()))?;
	let query = ChatSearchQuery::try_new(raw_query)
		.map_err(|e| Error::Chat(format!("tool argument query: {e}")))?;

	let results = cross_chat::search_conversations(
		db,
		ctx.user_id,
		ctx.artifact_id,
		ctx.project_id,
		ctx.group_id,
		&query,
		artifact_only,
	)?;

	Ok(ToolOutput::Text(untrusted_block(
		"chat_search",
		&format_chat_search(&results, ctx.artifact_id, ctx.project_id, ctx.group_id),
	)))
}

/// Formats one `chat_search` result per chat: id, title, date, optional
/// "linked to this artifact" / "in this project" / "in this group" marks, and
/// the last-response snippet.
fn format_chat_search(
	results: &[ChatSearchResult],
	current_artifact: Option<ArtifactId>,
	current_project: Option<ProjectId>,
	current_group: Option<GroupId>,
) -> String {
	if results.is_empty() {
		return "No matching chats found.".to_string();
	}
	let mut out = String::from("Chat search results:\n\n");
	for result in results {
		out.push_str(&format!("- id: {}\n", result.id));
		out.push_str(&format!(
			"  title: {}\n",
			result
				.title
				.as_ref()
				.map(|title| title.to_string())
				.unwrap_or_else(|| "(untitled)".to_string())
		));
		out.push_str(&format!("  date: {}\n", result.updated_at.format("%Y-%m-%d")));

		if result.artifact_id.is_some() && result.artifact_id == current_artifact {
			out.push_str("  artifact: linked to this artifact\n");
		}

		if result.project_id.is_some() && result.project_id == current_project {
			out.push_str("  project: in this project\n");
		}

		if result.group_id.is_some() && result.group_id == current_group {
			out.push_str("  group: in this group\n");
		}

		if !result.snippet.is_empty() {
			out.push_str(&format!("  snippet: {}\n", result.snippet));
		}

		out.push('\n');
	}
	out
}

/// Reads one earlier conversation as a bounded transcript and returns it as
/// the tool result.
fn chat_read(
	ctx: &ToolContext,
	conversation_id: ConversationId,
	limit: ChatReadLimit,
) -> Result<ToolOutput> {
	let db =
		ctx.db.as_deref().ok_or_else(|| Error::Chat("chat history is unavailable".to_string()))?;
	// A private conversation's transcript is readable only from itself; every
	// other chat's model reads the call as refused. Another user's or a
	// deleted conversation still reads as not found inside.
	if conversation_id != ctx.conversation_id {
		let target = conversations::load_owned_conversation(db, ctx.user_id, conversation_id)?;
		if target.private.value() {
			return Err(Error::Chat(
				"that conversation is private and cannot be read from here".to_string(),
			));
		}
	}

	cross_chat::read_conversation(db, ctx.user_id, conversation_id, limit)
		.map(|text| ToolOutput::Text(untrusted_block("chat_read", &text)))
}

#[cfg(test)]
#[path = "chat_tools.test.rs"]
mod test;
