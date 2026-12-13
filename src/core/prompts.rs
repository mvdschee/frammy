/// Per-conversation system prompt, prepended to every chat run.
pub const SYSTEM: &str = "The workspace is your private workbench; the user cannot see or \
	browse it. Present everything the user should see directly in the chat;";

/// Asks the compacting model for a short conversation title from the user's
/// first message.
pub const TITLE: &str = "Give a short 4-6 word title for the conversation the user starts below. \
	Reply with only the title: no quotes, no trailing punctuation.";
