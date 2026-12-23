use crate::{
	Error, Result,
	core::{
		handlers::{
			chat::chat_tools::{ToolContext, ToolOutput, execute_tool},
			filesystem,
		},
		models::{
			chat::conversations::MediaType,
			filesystem::{ArtifactPath, ConversationPath, SafePath, ToolWorkspace},
		},
	},
	services::providers::ToolCall,
	utils::TestDir,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::json;

/// A real 1x1 transparent PNG so the image sniffer recognises the bytes.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn png() -> Result<Vec<u8>> {
	BASE64.decode(PNG).map_err(|e| Error::Config(e.to_string()))
}

fn call(name: &str, arguments: serde_json::Value) -> ToolCall {
	ToolCall {
		id: "call-1".to_string(),
		name: name.to_string(),
		arguments_json: arguments.to_string(),
	}
}

/// A context under a fresh temp dir: the conversation workspace always exists,
/// and the file-tool workspace is either the artifact folder or that same
/// conversation workspace.
fn context(dir: &TestDir, linked: bool) -> Result<ToolContext> {
	let base = dir.path_str();
	let workspace_dir = filesystem::safe_path(&base, "user/workspaces/chat")?;
	let artifact_dir = filesystem::safe_path(&base, "user/artifacts/design")?;
	filesystem::create_dir(&workspace_dir)?;
	filesystem::create_dir(&artifact_dir)?;

	let workspace: ToolWorkspace = if linked {
		ArtifactPath::from(artifact_dir).into()
	} else {
		ConversationPath::from(workspace_dir.clone()).into()
	};

	Ok(ToolContext {
		workspace,
		attachments: ConversationPath::from(workspace_dir),
		memories: filesystem::safe_path(&base, "user/memories")?,
		search: None,
	})
}

fn exists(dir: &TestDir, relative: &str) -> Result<bool> {
	let path = filesystem::safe_path(&dir.path_str(), relative)?;
	Ok(filesystem::check_path_exists(&path))
}

fn write_under(dir: &TestDir, relative: &str, bytes: &[u8]) -> Result<SafePath> {
	filesystem::write_file_under(&dir.path_str(), relative, bytes)
}

fn text(output: ToolOutput) -> Result<String> {
	match output {
		ToolOutput::Text(text) => Ok(text),
		ToolOutput::Image {
			..
		} => Err(Error::Chat("expected text output".to_string())),
	}
}

#[test]
fn linked_tools_work_in_the_artifact_folder() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-linked")?;
	let ctx = context(&dir, true)?;

	// writes and reads land in the artifact folder, not the conversation workspace
	let out = text(execute_tool(
		&call(
			"write_file",
			json!({
				"path": "index.html",
				"content": "<h1>studio</h1>"
			}),
		),
		&ctx,
	)?)?;
	assert!(out.contains("wrote index.html"));
	assert!(exists(&dir, "user/artifacts/design/index.html")?);
	assert!(!exists(&dir, "user/workspaces/chat/index.html")?);

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "assets/app.css",
				"content": "body { color: red; }"
			}),
		),
		&ctx,
	)?;
	let listing = text(execute_tool(&call("list_files", json!({})), &ctx)?)?;
	assert_eq!(listing, "assets/\nassets/app.css\nindex.html");

	let read = text(execute_tool(&call("read_file", json!({"path": "index.html"})), &ctx)?)?;
	assert_eq!(read, "<h1>studio</h1>");
	let nested = text(execute_tool(&call("read_file", json!({"path": "assets/app.css"})), &ctx)?)?;
	assert_eq!(nested, "body { color: red; }");

	let shared = text(execute_tool(&call("share_file", json!({"path": "index.html"})), &ctx)?)?;
	assert!(shared.contains("shared index.html"));

	// traversal above the workspace root is rejected before any filesystem access
	write_under(&dir, "user/workspaces/chat/secret.txt", b"secret")?;
	let err =
		execute_tool(&call("read_file", json!({"path": "../workspaces/chat/secret.txt"})), &ctx);
	assert!(matches!(err, Err(Error::Chat(_))));
	let err = execute_tool(
		&call(
			"write_file",
			json!({
				"path": "../../escape.txt",
				"content": "x"
			}),
		),
		&ctx,
	);
	assert!(matches!(err, Err(Error::Chat(_))));
	Ok(())
}

#[test]
fn unlinked_tools_still_work_in_the_conversation_workspace() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-unlinked")?;
	let ctx = context(&dir, false)?;

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "notes.txt",
				"content": "plain chat"
			}),
		),
		&ctx,
	)?;
	assert!(exists(&dir, "user/workspaces/chat/notes.txt")?);
	assert!(!exists(&dir, "user/artifacts/design/notes.txt")?);

	let read = text(execute_tool(&call("read_file", json!({"path": "notes.txt"})), &ctx)?)?;
	assert_eq!(read, "plain chat");
	let listing = text(execute_tool(&call("list_files", json!({})), &ctx)?)?;
	assert_eq!(listing, "notes.txt");
	Ok(())
}

#[test]
fn view_image_resolves_workspace_images_and_falls_back_to_attachments() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-view-image")?;
	let ctx = context(&dir, true)?;
	let bytes = png()?;

	// an artifact image resolves in the artifact workspace first
	write_under(&dir, "user/artifacts/design/logo.png", &bytes)?;
	let image = execute_tool(&call("view_image", json!({"path": "logo.png"})), &ctx)?;
	match image {
		ToolOutput::Image {
			media_type,
			data,
			note,
		} => {
			assert_eq!(media_type, MediaType::Png);
			assert_eq!(data, bytes);
			assert!(note.contains("logo.png"));
		},
		ToolOutput::Text(_) => return Err(Error::Chat("expected an image output".to_string())),
	}

	// a conversation attachment stays reachable through the attachments root
	write_under(&dir, "user/workspaces/chat/attachments/photo.png", &bytes)?;
	let image = execute_tool(&call("view_image", json!({"path": "attachments/photo.png"})), &ctx)?;
	match image {
		ToolOutput::Image {
			media_type,
			data,
			note,
		} => {
			assert_eq!(media_type, MediaType::Png);
			assert_eq!(data, bytes);
			assert!(note.contains("attachments/photo.png"));
		},
		ToolOutput::Text(_) => return Err(Error::Chat("expected an image output".to_string())),
	}

	// missing in both roots is the normal does-not-exist tool error
	let missing = execute_tool(&call("view_image", json!({"path": "missing.png"})), &ctx);
	assert!(matches!(missing, Err(Error::Chat(_))));
	Ok(())
}
