use crate::{
	Error, Result,
	core::models::filesystem::ConversationPath,
	services::providers::{ToolCall, ToolDef},
};

/// Tools offered to the model, in a stable order. `workspace` scopes every
/// path tool to the session workspace.
pub fn registered_tools(_workspace: &ConversationPath) -> Vec<ToolDef> {
	Vec::new() // filled with the sandboxed tool set in a follow-up
}

/// Executes one tool call in the sandbox, inside `workspace`.
/// Returns the tool output (or a tool error) as text for the model.
pub fn execute_tool(_call: &ToolCall, _workspace: &ConversationPath) -> Result<String> {
	Err(Error::Chat("no tools registered yet".to_string()))
}
