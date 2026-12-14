//! Prompts: the system prompts and tool descriptions for the LLM.

/// Per-conversation system prompt, prepended to every chat run.
pub const SYSTEM: &str = "The workspace is your private workbench; the user cannot see or \
	browse it. Present everything the user should see directly in the chat;";

/// Asks the compacting model for a short conversation title from the user's
/// first message.
pub const TITLE: &str = "Give a short 4-6 word title for the conversation the user starts below. \
	Reply with only the title: no quotes, no trailing punctuation.";

/// Revises the user's system instruction from their memory files, for the
/// gather-preferences flow. The reply becomes the proposed instruction the
/// user reviews line by line.
pub const INSTRUCTION_GATHER: &str = "You revise the user's personal system instruction for their workspace. \
	You receive the current instruction and the user's memory files: durable notes about them, \
	their people, projects and preferences. The instruction holds only standing behavioural rules \
	for how you communicate and work in every chat: style, tone, what to do or avoid, how to help. \
	Fold in anything the memories clearly say the assistant should do differently, and drop anything \
	contradicted, resolved or no longer relevant. Never copy facts from the memories into the \
	instruction: specific projects, people, and other details already live in the memory \
	files, which are injected into chats on their own; phrase every rule generally instead of \
	naming particular projects or tools. Keep the user's own wording where possible, keep it short \
	and imperative, and never contradict the workspace's base rules. \
	Reply with only the revised instruction text: no quotes, no code fences, no commentary.";

/// Introduces the memory block in the chat system prompt: the profile
/// always in context, the index of everything saved.
pub const MEMORIES_PREAMBLE: &str = "The user's durable memory files: their profile first, then an index \
	of everything saved.";

/// Precedes the memory index: one summary line per file, full text on demand.
pub const MEMORY_INDEX_PREAMBLE: &str = "One line per file; read the full file with `read_memory` \
	when the conversation touches it.";

/// Description of the `read_memory` tool.
pub const READ_MEMORY_TOOL: &str = "Reads one of the user's memory files in full (max 64 KiB), \
	e.g. to get a memory's details before updating it.";

/// Description of the `save_memory` tool: states the file format and when
/// the agent should reach for it.
pub const SAVE_MEMORY_TOOL: &str = "Creates or updates one of the user's durable memory files, so you \
	remember them across chats. Use it when the user shares something worth keeping: a person, \
	project, topic, preference or lasting fact. Sort memories by folder: profile.md, people/, \
	projects/, topics/, areas/. Start each file with YAML frontmatter carrying name and \
	description, mention other memories as [[name]] wiki links, and update or correct an \
	existing memory file instead of duplicating it. Only what the user would want remembered — \
	never secrets.";

/// Description of the `delete_memory` tool.
pub const DELETE_MEMORY_TOOL: &str = "Deletes one of the user's memory files, e.g. when the user \
	asks you to forget something or a memory is no longer relevant.";
