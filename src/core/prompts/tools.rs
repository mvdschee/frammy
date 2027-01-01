//! Tool descriptions: one constant per tool the model sees, so every
//! description lives next to the others instead of inline in
//! `chat_tools.rs`. Per-parameter schema descriptions stay with the tool
//! definitions; the when-not-to-use rules for a tool group live in the
//! system prompt (e.g. `CROSS_CHAT_TOOLS`), not here.

/// Description of the `get_current_time` tool.
pub const GET_CURRENT_TIME_TOOL: &str = "Returns the current UTC time in RFC 3339 format.";

/// Description of the `list_files` tool.
pub const LIST_FILES_TOOL: &str = "Lists files in the chat's filesystem recursively. `/` \
	shows the root and every mounted folder (`/attachments/`, `/project/`, …).";

/// Description of the `read_file` tool.
pub const READ_FILE_TOOL: &str = "Reads a UTF-8 text file from the chat's filesystem (max 64 \
	KiB). Use the paths from the Files section, e.g. `example.html` or \
	`/attachments/example.html`.";

/// Description of the `write_file` tool.
pub const WRITE_FILE_TOOL: &str = "Creates or overwrites a UTF-8 text file in a writable \
	folder of the chat's filesystem (max 256 KiB), creating parent directories. Read-only \
	mounts refuse writes.";

/// Description of the `edit_file` tool.
pub const EDIT_FILE_TOOL: &str = "Edits an existing file by replacing exact text. `old_string` \
	must match once unless `replace_all`. Prefer over write_file.";

/// Description of the `bash` tool: terse, but names the interpreters and
/// versions installed in the sandbox image (so the model never guesses)
/// and the running rules.
pub const BASH_TOOL: &str = "Runs a shell command (`sh -c`) in the sandbox from the chat root \
	(relative paths are the chat's `/`); mounted folders appear at their virtual paths as the \
	Files section lists. Available: python3 3.13.5 (pip needs a venv), node 20.19.2, npm \
	11.21.3, and the usual shell utilities. Network is on; no CPU or memory limits — keep \
	commands small.";

/// Description of the `view_image` tool.
pub const VIEW_IMAGE_TOOL: &str = "Loads an image from the chat's filesystem (e.g. a user upload \
	at `/attachments/photo.png`) so you can see it again after it left your context.";

/// Description of the `render_preview` tool.
pub const RENDER_PREVIEW_TOOL: &str = "Renders a page in the chat's filesystem to a PNG \
	screenshot; the default is `index.html` in the primary work folder. Check a design after \
	editing.";

/// Description of the `studio_contract` tool: the on-demand file contract for
/// artifact chats.
pub const STUDIO_CONTRACT_TOOL: &str = "Returns the studio file contract for this artifact: the \
	files to write, their formats and the preview's sandbox rules. Call before creating or \
	changing design files.";

/// Description of the `share_file` tool.
pub const SHARE_FILE_TOOL: &str = "Gives a file from the chat's filesystem to the user in the \
	chat as a file card.";

/// Description of the `chat_search` tool.
pub const CHAT_SEARCH_TOOL: &str = "Searches the user's other chats by title and last assistant \
	response; chats linked to the current artifact, then chats in the same project or group, \
	come first. Follow the Earlier chats rules.";

/// Description of the `chat_read` tool.
pub const CHAT_READ_TOOL: &str = "Reads one earlier chat: compaction summary plus recent messages \
	(tool-call names kept, bodies capped). Use an id from chat_search.";

/// Description of the `web_search` tool.
pub const WEB_SEARCH_TOOL: &str = "Searches the web and returns titles, URLs and short \
	descriptions. Report findings and cite titles with URLs; use web_fetch only for more detail.";

/// Description of the `web_fetch` tool.
pub const WEB_FETCH_TOOL: &str =
	"Fetches a web page by URL and returns its content as markdown (truncated at a size cap).";

/// Description of the `read_memory` tool.
pub const READ_MEMORY_TOOL: &str = "Reads one of the user's memory files in full, e.g. to get a \
	memory's details before updating it.";

/// Description of the `save_memory` tool: states the file format and when
/// the agent should reach for it.
pub const SAVE_MEMORY_TOOL: &str = "Creates or updates one of the user's durable memory files so \
	you remember them across chats. Use it when the user shares something worth keeping: a \
	person, project, topic, preference or lasting fact. Sort memories by folder: profile.md, \
	people/, projects/, topics/, areas/. Start each file with YAML frontmatter carrying name \
	and description, link other memories as [[name]] wiki links, and update or correct an \
	existing file instead of duplicating it. Only what the user would want remembered — never \
	secrets.";

/// Description of the `delete_memory` tool.
pub const DELETE_MEMORY_TOOL: &str = "Deletes one of the user's memory files, e.g. when the user \
	asks you to forget something or a memory is no longer relevant.";
