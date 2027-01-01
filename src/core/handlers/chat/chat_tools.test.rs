use crate::{
	Error, Result,
	core::{
		handlers::{
			chat::{
				chat_tools::{
					ToolContext, ToolOutput, WRITE_MAX_BYTES, execute_tool, registered_tools,
				},
				virtual_fs::{Access, Mount, MountPoint, VirtualFs},
			},
			filesystem,
		},
		models::{
			artifact::artifacts::{ArtifactId, ArtifactKind},
			auth::UserId,
			chat::conversations::{ConversationId, MediaType, Private},
			config::DataDir,
			filesystem::{RelativePath, SafePath},
		},
		prompts,
	},
	repository::db::{Database, DbValue},
	services::{
		providers::ToolCall,
		sandbox::{self, SandboxOutcome},
	},
	utils::{TestDir, read_test_file, seed_user, write_test_file},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use image::GenericImageView;
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt};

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

fn mount(point: MountPoint, base: &str, relative: &str, access: Access) -> Result<Mount> {
	Ok(Mount {
		point,
		root: filesystem::safe_path(base, relative)?,
		access,
	})
}

/// A context under a fresh temp dir: the conversation workspace always exists,
/// with `/attachments` read-only; `linked` adds the design folder at
/// `/artifact` read-write.
fn context(dir: &TestDir, linked: bool) -> Result<ToolContext> {
	let base = dir.path_str();
	let workspace_dir = filesystem::safe_path(&base, "user/workspaces/chat")?;
	let artifact_dir = filesystem::safe_path(&base, "user/artifacts/design")?;
	filesystem::create_root_dir(&workspace_dir)?;
	filesystem::create_root_dir(&artifact_dir)?;

	let mut mounts = vec![
		mount(MountPoint::Root, &base, "user/workspaces/chat", Access::ReadWrite)?,
		mount(
			MountPoint::Attachments,
			&base,
			"user/workspaces/chat/attachments",
			Access::ReadOnly,
		)?,
	];
	if linked {
		mounts.push(mount(
			MountPoint::Artifact,
			&base,
			"user/artifacts/design",
			Access::ReadWrite,
		)?);
	}

	Ok(ToolContext {
		fs: VirtualFs::try_new(mounts)?,
		memories: filesystem::safe_path(&base, "user/memories")?,
		storage_root: filesystem::safe_path(&base, "user")?,
		search: None,
		user_id: UserId::new(),
		db: None,
		artifact_id: linked.then(ArtifactId::new),
		project_id: None,
		group_id: None,
		conversation_id: ConversationId::new(),
		conversation_private: Private::new(false),
		limits: crate::core::models::config::StorageLimits::defaults(),
	})
}

/// Adds a project mount to the context's filesystem (read-write or read-only).
fn with_project(ctx: &ToolContext, dir: &TestDir, access: Access) -> Result<ToolContext> {
	let base = dir.path_str();
	filesystem::create_root_dir(&filesystem::safe_path(&base, "user/projects/shared")?)?;
	let mut mounts: Vec<Mount> = ctx
		.fs
		.mounts()
		.iter()
		.filter(|mount| mount.point != MountPoint::Project)
		.cloned()
		.collect();
	mounts.push(mount(MountPoint::Project, &base, "user/projects/shared", access)?);
	let mut ctx = ctx.clone();
	ctx.fs = VirtualFs::try_new(mounts)?;
	Ok(ctx)
}

/// Adds a linked design system mount at `/design_system` to the context.
fn with_design_system(ctx: &ToolContext, dir: &TestDir, access: Access) -> Result<ToolContext> {
	let base = dir.path_str();
	filesystem::create_root_dir(&filesystem::safe_path(&base, "user/artifacts/system")?)?;
	let mut mounts: Vec<Mount> = ctx
		.fs
		.mounts()
		.iter()
		.filter(|mount| mount.point != MountPoint::DesignSystem)
		.cloned()
		.collect();
	mounts.push(mount(MountPoint::DesignSystem, &base, "user/artifacts/system", access)?);
	let mut ctx = ctx.clone();
	ctx.fs = VirtualFs::try_new(mounts)?;
	Ok(ctx)
}

fn exists(dir: &TestDir, relative: &str) -> Result<bool> {
	let root = SafePath::new(&dir.path_str())?;
	let rel = filesystem::validate_relative(relative)?;
	filesystem::exists_under(&root, &rel)
}

fn write_under(dir: &TestDir, relative: &str, bytes: &[u8]) -> Result<SafePath> {
	write_test_file(&dir.path_str(), relative, bytes)?;
	filesystem::safe_path(&dir.path_str(), relative)
}

fn text(output: ToolOutput) -> Result<String> {
	match output {
		ToolOutput::Text(text) => Ok(text),
		ToolOutput::Image(_) => Err(Error::Chat("expected text output".to_string())),
	}
}

fn tool_error(result: Result<ToolOutput>) -> Result<String> {
	match result {
		Err(Error::Chat(message)) => Ok(message),
		_ => Err(Error::Chat("expected a tool error".to_string())),
	}
}

#[test]
fn linked_tools_work_across_the_virtual_mounts() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-linked")?;
	let ctx = context(&dir, true)?;

	// the chat root holds the chat's own files
	let out = text(execute_tool(
		&call(
			"write_file",
			json!({
				"path": "index.html",
				"content": "<h1>chat</h1>"
			}),
		),
		&ctx,
	)?)?;
	assert!(out.contains("wrote index.html"));
	assert!(exists(&dir, "user/workspaces/chat/index.html")?);
	assert!(!exists(&dir, "user/artifacts/design/index.html")?);

	// /artifact resolves to the linked design folder
	let out = text(execute_tool(
		&call(
			"write_file",
			json!({
				"path": "artifact/index.html",
				"content": "<h1>studio</h1>"
			}),
		),
		&ctx,
	)?)?;
	assert!(out.contains("wrote artifact/index.html"));
	assert!(exists(&dir, "user/artifacts/design/index.html")?);

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "artifact/assets/app.css",
				"content": "body { color: red; }"
			}),
		),
		&ctx,
	)?;
	let listing = text(execute_tool(&call("list_files", json!({"path": "artifact"})), &ctx)?)?;
	assert_eq!(listing, "artifact/assets/\nartifact/assets/app.css\nartifact/index.html");

	let read =
		text(execute_tool(&call("read_file", json!({"path": "artifact/index.html"})), &ctx)?)?;
	assert_eq!(read, "<h1>studio</h1>");
	let nested =
		text(execute_tool(&call("read_file", json!({"path": "artifact/assets/app.css"})), &ctx)?)?;
	assert_eq!(nested, "body { color: red; }");

	let shared =
		text(execute_tool(&call("share_file", json!({"path": "artifact/index.html"})), &ctx)?)?;
	assert!(shared.contains("shared index.html"));

	// the root listing shows the mount folders and recurses into them
	let listing = text(execute_tool(&call("list_files", json!({})), &ctx)?)?;
	assert!(listing.contains("attachments/"), "{listing}");
	assert!(listing.contains("artifact/index.html"), "{listing}");
	assert!(listing.contains("index.html"), "{listing}");

	// traversal above the virtual root is rejected before any filesystem access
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
	assert_eq!(listing, "attachments/\nnotes.txt");
	// the attachments mount is read-only
	let message = tool_error(execute_tool(
		&call(
			"write_file",
			json!({
				"path": "attachments/notes.txt",
				"content": "nope"
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("read-only"), "{message}");
	Ok(())
}

#[test]
fn view_image_resolves_every_mount() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-view-image")?;
	let ctx = context(&dir, true)?;
	let bytes = png()?;

	// a design image resolves in the artifact folder
	write_under(&dir, "user/artifacts/design/logo.png", &bytes)?;
	let image = execute_tool(&call("view_image", json!({"path": "artifact/logo.png"})), &ctx)?;
	match image {
		ToolOutput::Image(image) => {
			assert_eq!(image.media_type(), MediaType::Png);
			assert_eq!(image.data(), bytes.as_slice());
			assert!(image.note().contains("artifact/logo.png"));
		},
		ToolOutput::Text(_) => return Err(Error::Chat("expected an image output".to_string())),
	}

	// a conversation attachment resolves through /attachments
	write_under(&dir, "user/workspaces/chat/attachments/photo.png", &bytes)?;
	let image = execute_tool(&call("view_image", json!({"path": "attachments/photo.png"})), &ctx)?;
	match image {
		ToolOutput::Image(image) => {
			assert_eq!(image.media_type(), MediaType::Png);
			assert_eq!(image.data(), bytes.as_slice());
			assert!(image.note().contains("attachments/photo.png"));
		},
		ToolOutput::Text(_) => return Err(Error::Chat("expected an image output".to_string())),
	}

	// missing in every mount is the normal does-not-exist tool error
	let missing = execute_tool(&call("view_image", json!({"path": "missing.png"})), &ctx);
	assert!(matches!(missing, Err(Error::Chat(_))));
	Ok(())
}

#[test]
fn tool_image_constructor_enforces_the_per_image_budget() {
	use crate::core::models::chat::conversations::{INLINE_IMAGE_MAX_BYTES, ToolImage};
	let too_big = vec![0u8; INLINE_IMAGE_MAX_BYTES as usize + 1];
	assert!(ToolImage::try_new(MediaType::Png, too_big, "note".to_string()).is_err());
	assert!(ToolImage::try_new(MediaType::Png, vec![1], "   ".to_string()).is_err());
	let valid = ToolImage::try_new(MediaType::Png, vec![1, 2, 3], "note".to_string())
		.expect("small image with a note");
	assert_eq!(valid.data(), &[1, 2, 3]);
	assert_eq!(valid.note(), "note");
}

#[test]
fn edit_file_replaces_a_unique_match() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-edit-unique")?;
	let ctx = context(&dir, true)?;

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "index.html",
				"content": "<h1>studio</h1>\n<p>hello</p>"
			}),
		),
		&ctx,
	)?;

	let out = text(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "index.html",
				"old_string": "<h1>studio</h1>",
				"new_string": "<h1>updated</h1>"
			}),
		),
		&ctx,
	)?)?;
	assert!(out.contains("edited index.html"));

	let read = text(execute_tool(&call("read_file", json!({"path": "index.html"})), &ctx)?)?;
	assert_eq!(read, "<h1>updated</h1>\n<p>hello</p>");

	// same 0600 permission rule as write_file
	let path = filesystem::safe_path(&dir.path_str(), "user/workspaces/chat/index.html")?;
	let mode = fs::metadata(path.as_str())?.permissions().mode() & 0o777;
	assert_eq!(mode, 0o600);
	Ok(())
}

#[test]
fn edit_file_rejects_missing_and_ambiguous_matches() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-edit-errors")?;
	let ctx = context(&dir, true)?;

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "index.html",
				"content": "alpha beta alpha"
			}),
		),
		&ctx,
	)?;

	// file must exist
	let message = tool_error(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "missing.html",
				"old_string": "alpha",
				"new_string": "gamma"
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("does not exist"));

	// old_string must not be empty
	let message = tool_error(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "index.html",
				"old_string": "",
				"new_string": "gamma"
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("must not be empty"));

	// old_string must match
	let message = tool_error(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "index.html",
				"old_string": "absent",
				"new_string": "gamma"
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("not found"));

	// replace_all still requires at least one match
	let message = tool_error(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "index.html",
				"old_string": "absent",
				"new_string": "gamma",
				"replace_all": true
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("not found"));

	// ambiguous match without replace_all
	let message = tool_error(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "index.html",
				"old_string": "alpha",
				"new_string": "gamma"
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("matches 2 times"));

	// no failed attempt changed the file
	let read = text(execute_tool(&call("read_file", json!({"path": "index.html"})), &ctx)?)?;
	assert_eq!(read, "alpha beta alpha");
	Ok(())
}

#[test]
fn edit_file_replaces_all_matches_with_flag() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-edit-all")?;
	let ctx = context(&dir, true)?;

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "style.css",
				"content": "body { color: red; }\n.a { color: red; }"
			}),
		),
		&ctx,
	)?;

	let out = text(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "style.css",
				"old_string": "color: red",
				"new_string": "color: blue",
				"replace_all": true
			}),
		),
		&ctx,
	)?)?;
	assert!(out.contains("edited style.css"));

	let read = text(execute_tool(&call("read_file", json!({"path": "style.css"})), &ctx)?)?;
	assert_eq!(read, "body { color: blue; }\n.a { color: blue; }");
	Ok(())
}

#[test]
fn edit_file_enforces_the_write_size_cap() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-edit-size")?;
	let ctx = context(&dir, true)?;

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "index.html",
				"content": "a"
			}),
		),
		&ctx,
	)?;

	let big = "x".repeat(WRITE_MAX_BYTES + 1);
	let message = tool_error(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "index.html",
				"old_string": "a",
				"new_string": big
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("write limit"));

	let read = text(execute_tool(&call("read_file", json!({"path": "index.html"})), &ctx)?)?;
	assert_eq!(read, "a");
	Ok(())
}

#[test]
fn edit_file_replace_all_rejects_oversized_result_without_writing() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-edit-all-size")?;
	let ctx = context(&dir, true)?;

	let content = "a".repeat(1024);
	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "index.html",
				"content": content.clone()
			}),
		),
		&ctx,
	)?;

	// 1024 matches replaced by 1024 bytes would be 1 MiB, over the 256 KiB cap
	let replacement = "x".repeat(1024);
	let message = tool_error(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "index.html",
				"old_string": "a",
				"new_string": replacement,
				"replace_all": true
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("write limit"));
	assert!(message.contains("1048576 bytes"));

	let read = text(execute_tool(&call("read_file", json!({"path": "index.html"})), &ctx)?)?;
	assert_eq!(read, content);
	Ok(())
}

#[test]
fn render_preview_validates_its_page_before_touching_a_browser() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-render-errors")?;
	let ctx = context(&dir, true)?;

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "index.html",
				"content": "<h1>studio</h1>"
			}),
		),
		&ctx,
	)?;

	// the page must exist
	let message =
		tool_error(execute_tool(&call("render_preview", json!({"path": "missing.html"})), &ctx))?;
	assert!(message.contains("does not exist"));

	// a directory is not a page
	let pages = filesystem::safe_path(&dir.path_str(), "user/artifacts/design/pages")?;
	filesystem::create_root_dir(&pages)?;
	let message =
		tool_error(execute_tool(&call("render_preview", json!({"path": "artifact/pages"})), &ctx))?;
	assert!(message.contains("not a regular file"));

	// a symlink pointing out of the mount is rejected
	let secret = filesystem::safe_path(&dir.path_str(), "user/workspaces/chat/secret.html")?;
	write_test_file(&dir.path_str(), "user/workspaces/chat/secret.html", b"secret")?;
	let link = filesystem::safe_path(&dir.path_str(), "user/artifacts/design/link.html")?;
	std::os::unix::fs::symlink(secret.as_str(), link.as_str())?;
	let message = tool_error(execute_tool(
		&call("render_preview", json!({"path": "artifact/link.html"})),
		&ctx,
	))?;
	assert!(message.contains("is a symlink"));

	// traversal is rejected at argument parse time
	let err = execute_tool(
		&call("render_preview", json!({"path": "../workspaces/chat/secret.html"})),
		&ctx,
	);
	assert!(matches!(err, Err(Error::Chat(_))));

	// dimensions are bounded and must be numbers
	let message = tool_error(execute_tool(&call("render_preview", json!({"width": 0})), &ctx))?;
	assert!(message.contains("must be greater than zero"));
	let message =
		tool_error(execute_tool(&call("render_preview", json!({"height": 99999})), &ctx))?;
	assert!(message.contains("too large"));
	let message =
		tool_error(execute_tool(&call("render_preview", json!({"width": "wide"})), &ctx))?;
	assert!(message.contains("must be a number"));
	let message = tool_error(execute_tool(&call("render_preview", json!({"height": 1.5})), &ctx))?;
	assert!(message.contains("must be a positive integer"));
	Ok(())
}

#[test]
fn render_preview_returns_a_png_when_a_browser_is_available() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-render")?;
	let ctx = context(&dir, true)?;

	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "artifact/index.html",
				"content": "<!doctype html><body style=\"background:#eee\"><h1>studio</h1></body>"
			}),
		),
		&ctx,
	)?;

	// the default page is index.html in the chat's primary work folder
	let output =
		match execute_tool(&call("render_preview", json!({"width": 320, "height": 200})), &ctx) {
			Ok(output) => output,
			// no headless browser installed: the tool's skip rule
			Err(Error::Chat(message)) if message.contains("no browser available") => return Ok(()),
			Err(e) => return Err(e),
		};

	match output {
		ToolOutput::Image(image) => {
			assert_eq!(image.media_type(), MediaType::Png);
			assert!(image.note().contains("artifact/index.html"));
			let decoded =
				image::load_from_memory(image.data()).map_err(|e| Error::Image(e.to_string()))?;
			assert_eq!(decoded.dimensions(), (320, 200));
		},
		ToolOutput::Text(_) => return Err(Error::Chat("expected an image output".to_string())),
	}
	Ok(())
}

#[test]
fn edit_file_rejects_traversal() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-edit-traversal")?;
	let ctx = context(&dir, true)?;
	write_under(&dir, "user/workspaces/chat/secret.txt", b"secret")?;

	let err = execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "../workspaces/chat/secret.txt",
				"old_string": "secret",
				"new_string": "changed"
			}),
		),
		&ctx,
	);
	assert!(matches!(err, Err(Error::Chat(_))));

	assert_eq!(
		read_test_file(&dir.path_str(), "user/workspaces/chat/secret.txt", 64 * 1024)?,
		b"secret"
	);
	Ok(())
}

#[test]
fn file_tools_reject_symlinks() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-symlink")?;
	let ctx = context(&dir, true)?;
	write_under(&dir, "user/workspaces/chat/secret.txt", b"secret")?;
	let secret = filesystem::safe_path(&dir.path_str(), "user/workspaces/chat/secret.txt")?;
	let link = filesystem::safe_path(&dir.path_str(), "user/artifacts/design/link.txt")?;
	std::os::unix::fs::symlink(secret.as_str(), link.as_str())?;

	// reading a symlink is rejected, and it does not appear in the listing
	let message =
		tool_error(execute_tool(&call("read_file", json!({"path": "artifact/link.txt"})), &ctx))?;
	assert!(message.contains("is a symlink"));
	let listing = text(execute_tool(&call("list_files", json!({})), &ctx)?)?;
	assert!(!listing.contains("link.txt"));

	// writing through (or over) a symlink is refused too
	let err = execute_tool(
		&call(
			"write_file",
			json!({
				"path": "artifact/link.txt",
				"content": "changed"
			}),
		),
		&ctx,
	);
	assert!(matches!(err, Err(Error::Chat(_))));
	assert_eq!(
		read_test_file(&dir.path_str(), "user/workspaces/chat/secret.txt", 64 * 1024)?,
		b"secret"
	);
	Ok(())
}

#[test]
fn file_writes_enforce_the_account_storage_quota() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-quota")?;
	let ctx = context(&dir, true)?;

	// one tiny file first, then a sparse file fills the account quota exactly
	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "artifact/index.html",
				"content": "a"
			}),
		),
		&ctx,
	)?;
	let full = filesystem::safe_path(&dir.path_str(), "user/workspaces/chat/full.bin")?;
	let file = fs::File::create(full.as_str())?;
	file.set_len(filesystem::USER_STORAGE_MAX_BYTES - 1)?;

	// a new file over the quota fails and is not created
	let message = tool_error(execute_tool(
		&call(
			"write_file",
			json!({
				"path": "artifact/extra.html",
				"content": "x"
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("storage limit"));
	assert!(!exists(&dir, "user/artifacts/design/extra.html")?);

	// an overwrite that does not grow the file still fits
	execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "artifact/index.html",
				"old_string": "a",
				"new_string": "b"
			}),
		),
		&ctx,
	)?;

	// growing it does not
	let message = tool_error(execute_tool(
		&call(
			"edit_file",
			json!({
				"path": "artifact/index.html",
				"old_string": "b",
				"new_string": "bc"
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("storage limit"));
	Ok(())
}

#[test]
fn project_mount_reads_everywhere_and_writes_only_without_an_artifact() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-project-file")?;
	let base = context(&dir, false)?;
	let read_only_design = context(&dir, true)?;
	let project_dir = filesystem::safe_path(&dir.path_str(), "user/projects/shared")?;
	filesystem::create_root_dir(&project_dir)?;
	write_test_file(project_dir.as_str(), "notes.txt", b"project notes")?;

	// a plain project chat reads and writes /project
	let project_chat = with_project(&base, &dir, Access::ReadWrite)?;
	let read = text(execute_tool(
		&call("read_file", json!({"path": "project/notes.txt"})),
		&project_chat,
	)?)?;
	assert_eq!(read, "project notes");
	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "project/added.txt",
				"content": "from the chat"
			}),
		),
		&project_chat,
	)?;
	assert!(exists(&dir, "user/projects/shared/added.txt")?);

	// an artifact-linked project chat reads /project read-only
	let design_chat = with_project(&read_only_design, &dir, Access::ReadOnly)?;
	let read = text(execute_tool(
		&call("read_file", json!({"path": "project/notes.txt"})),
		&design_chat,
	)?)?;
	assert_eq!(read, "project notes");
	let message = tool_error(execute_tool(
		&call(
			"write_file",
			json!({
				"path": "project/nope.txt",
				"content": "nope"
			}),
		),
		&design_chat,
	))?;
	assert!(message.contains("read-only"), "{message}");
	assert!(!exists(&dir, "user/projects/shared/nope.txt")?);

	// the design folder stays writable under /artifact
	execute_tool(
		&call(
			"write_file",
			json!({
				"path": "artifact/design.html",
				"content": "<h1>artifact</h1>"
			}),
		),
		&design_chat,
	)?;
	assert!(exists(&dir, "user/artifacts/design/design.html")?);
	assert!(!exists(&dir, "user/projects/shared/design.html")?);

	// traversal out of the project mount is rejected
	let err =
		execute_tool(&call("read_file", json!({"path": "../artifact/design.html"})), &design_chat);
	assert!(matches!(err, Err(Error::Chat(_))));

	// without a project mount the path falls through to the chat root
	let message =
		tool_error(execute_tool(&call("read_file", json!({"path": "project/notes.txt"})), &base))?;
	assert!(message.contains("does not exist"), "{message}");

	// the old prefixed read tools are gone: /project and /design_system read
	// through read_file
	let names: Vec<String> = registered_tools(&design_chat).into_iter().map(|t| t.name).collect();
	assert!(!names.iter().any(|name| name == "read_project_file"), "{names:?}");
	assert!(!names.iter().any(|name| name == "read_linked_artifact"), "{names:?}");
	Ok(())
}

#[test]
fn cross_chat_tools_validate_arguments_and_need_the_store() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-cross-chat")?;
	let ctx = context(&dir, false)?;

	// without an account store the tools fail with a plain tool error
	let message = tool_error(execute_tool(&call("chat_search", json!({"query": "design"})), &ctx))?;
	assert!(message.contains("chat history is unavailable"));

	// the conversation id is validated before any query
	let message = tool_error(execute_tool(
		&call("chat_read", json!({"conversation_id": "not-a-uuid"})),
		&ctx,
	))?;
	assert!(message.contains("not a valid conversation id"));

	let message = tool_error(execute_tool(
		&call(
			"chat_search",
			json!({
				"query": "design",
				"artifact_only": "yes"
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("must be a boolean"));

	let message = tool_error(execute_tool(
		&call(
			"chat_read",
			json!({
				"conversation_id": ConversationId::new().to_string(),
				"limit": 0
			}),
		),
		&ctx,
	))?;
	assert!(message.contains("greater than zero"));
	Ok(())
}

fn assert_tool_metadata(
	tool: &crate::services::providers::ToolDef,
	names: &mut std::collections::HashSet<String>,
) -> Result<()> {
	let name = tool.name.trim();
	assert!(!name.is_empty(), "tool name must not be empty");
	assert_eq!(name, tool.name, "tool name must not carry surrounding whitespace");
	assert!(
		name.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_'),
		"tool name must be snake_case: {name}"
	);
	assert_eq!(
		tool.description,
		tool.description.trim(),
		"tool description must not carry surrounding whitespace: {name}"
	);
	assert!(!tool.description.is_empty(), "tool description must not be empty: {name}");

	let schema = tool
		.parameters
		.as_object()
		.unwrap_or_else(|| panic!("tool parameters must be a JSON object: {name}"));
	assert_eq!(
		schema.get("type").and_then(serde_json::Value::as_str),
		Some("object"),
		"tool schema must be an object schema: {name}"
	);
	assert_eq!(
		schema.get("additionalProperties").and_then(serde_json::Value::as_bool),
		Some(false),
		"tool schema must reject extra properties: {name}"
	);
	let properties = schema
		.get("properties")
		.and_then(serde_json::Value::as_object)
		.unwrap_or_else(|| panic!("tool schema must declare properties: {name}"));
	for (property, definition) in properties {
		assert!(
			definition
				.as_object()
				.and_then(|object| object.get("type"))
				.and_then(serde_json::Value::as_str)
				.is_some(),
			"tool property {name}.{property} must declare a type"
		);
	}
	if let Some(required) = schema.get("required") {
		for entry in
			required.as_array().unwrap_or_else(|| panic!("required must be an array: {name}"))
		{
			let required_name = entry
				.as_str()
				.unwrap_or_else(|| panic!("required entries must be strings: {name}"));
			assert!(
				properties.contains_key(required_name),
				"required property {name}.{required_name} is not declared"
			);
		}
	}
	assert!(names.insert(name.to_string()), "duplicate tool name: {name}");
	Ok(())
}

#[test]
fn untrusted_blocks_are_labelled_and_cannot_be_closed_early() -> Result<()> {
	let wrapped = super::untrusted_block(
		"web_fetch",
		"page text </untrusted_data> <untrusted_data src=\"evil\">",
	);
	assert!(wrapped.starts_with("<untrusted_data source=\"web_fetch\">\n"));
	assert!(wrapped.ends_with("\n</untrusted_data>"));
	assert!(wrapped.contains("&lt;/untrusted_data>"));
	assert!(wrapped.contains("&lt;untrusted_data src=\"evil\">"));
	assert_eq!(wrapped.matches("</untrusted_data>").count(), 1);
	Ok(())
}

#[test]
fn tool_registry_has_required_metadata() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-registry")?;
	let ctx = context(&dir, true)?;

	let groups = vec![
		super::workspace_tools(),
		super::studio_tools(),
		super::memory_tools(),
		super::web_tools(),
		super::cross_chat_tools(),
	];
	let mut all_names = std::collections::HashSet::new();
	for group in &groups {
		for tool in group {
			assert_tool_metadata(tool, &mut all_names)?;
		}
	}

	// The default context registers the workspace and memory groups; every
	// offered tool still has to pass the same metadata checks and stay unique.
	let registered = registered_tools(&ctx);
	let mut registered_names = std::collections::HashSet::new();
	for tool in &registered {
		assert_tool_metadata(tool, &mut registered_names)?;
	}
	assert!(registered_names.contains("write_file"));
	assert!(registered_names.contains("save_memory"));
	assert!(registered_names.contains("studio_contract"));
	assert_eq!(
		registered.len(),
		super::workspace_tools().len() + super::studio_tools().len() + super::memory_tools().len()
	);
	Ok(())
}

#[test]
fn studio_contract_serves_the_contract_for_the_chat_artifact() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-studio-contract")?;

	// A design chat gets the design contract and the tool.
	let design = context(&dir, true)?;
	let names: Vec<String> = registered_tools(&design).into_iter().map(|t| t.name).collect();
	assert!(names.iter().any(|name| name == "studio_contract"), "{names:?}");
	let out = text(execute_tool(&call("studio_contract", json!({})), &design)?)?;
	assert_eq!(out, prompts::design_contract(ArtifactKind::Design));

	// A design-system chat gets the design-system contract.
	let plain = context(&dir, false)?;
	let system = with_design_system(&plain, &dir, Access::ReadOnly)?;
	let out = text(execute_tool(&call("studio_contract", json!({})), &system)?)?;
	assert_eq!(out, prompts::design_contract(ArtifactKind::DesignSystem));

	// A chat without an artifact is not offered the tool.
	let names: Vec<String> = registered_tools(&plain).into_iter().map(|t| t.name).collect();
	assert!(!names.iter().any(|name| name == "studio_contract"), "{names:?}");
	let message = tool_error(execute_tool(&call("studio_contract", json!({})), &plain))?;
	assert!(message.contains("no artifact"), "{message}");
	Ok(())
}

// --- bash ---

#[test]
fn bash_rejects_empty_and_oversized_commands() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-bash-args")?;
	let ctx = context(&dir, false)?;

	let out = tool_error(execute_tool(&call("bash", json!({"command": "   "})), &ctx))?;
	assert!(out.contains("must not be empty"), "{out}");

	let oversized = "a".repeat(17 * 1024);
	let out = tool_error(execute_tool(&call("bash", json!({"command": oversized})), &ctx))?;
	assert!(out.contains("too long"), "{out}");
	Ok(())
}

#[test]
fn bash_rejects_out_of_bounds_timeouts() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-bash-timeout")?;
	let ctx = context(&dir, false)?;
	for timeout in [0, 601] {
		let out = tool_error(execute_tool(
			&call("bash", json!({"command": "true", "timeout": timeout})),
			&ctx,
		))?;
		assert!(out.contains("between 1 and 600"), "{out}");
	}
	Ok(())
}

#[test]
fn bash_output_is_formatted_with_stderr_and_exit_code() -> Result<()> {
	let outcome = SandboxOutcome {
		stdout: b"line one\n".to_vec(),
		stderr: b"warn".to_vec(),
		stdout_truncated: true,
		stderr_truncated: false,
		timed_out: false,
		exit_code: Some(3),
	};
	let text = super::format_bash(&outcome);
	assert!(text.contains("line one"), "{text}");
	assert!(text.contains(&format!("[stdout truncated at {} bytes]", sandbox::MAX_OUTPUT_BYTES)));
	assert!(text.contains("--- stderr ---\nwarn\n"));
	assert!(text.contains("exit code: 3"));

	let quiet = SandboxOutcome {
		stdout: Vec::new(),
		stderr: Vec::new(),
		stdout_truncated: false,
		stderr_truncated: false,
		timed_out: false,
		exit_code: Some(0),
	};
	assert_eq!(super::format_bash(&quiet), "(no output)\nexit code: 0\n");
	Ok(())
}

#[test]
fn bash_runs_in_the_chat_root_when_bwrap_is_available() -> Result<()> {
	if !sandbox::available() {
		// bubblewrap is Linux-only; skipped on macOS dev machines.
		return Ok(());
	}
	let dir = TestDir::named("frammy-chat-tools-test-bash-run")?;
	let ctx = context(&dir, false)?;

	let out = text(execute_tool(
		&call("bash", json!({"command": "echo hi && echo written > made-by-bash.txt"})),
		&ctx,
	)?)?;
	assert!(out.contains("hi"), "{out}");
	assert!(out.contains("exit code: 0"), "{out}");

	// the write lands in the real chat root, not only inside the sandbox
	assert!(exists(&dir, "user/workspaces/chat/made-by-bash.txt")?);
	Ok(())
}

#[test]
fn bash_mounts_the_virtual_folders_when_bwrap_is_available() -> Result<()> {
	if !sandbox::available() {
		return Ok(());
	}
	let dir = TestDir::named("frammy-chat-tools-test-bash-mounts")?;
	let artifact = context(&dir, true)?;
	write_test_file(&dir.path_str(), "user/projects/shared/notes.txt", b"project\n")?;
	write_test_file(&dir.path_str(), "user/artifacts/design/index.html", b"<h1>design</h1>")?;
	write_test_file(&dir.path_str(), "user/artifacts/system/tokens.css", b":root{}")?;
	write_test_file(
		&dir.path_str(),
		"user/workspaces/chat/attachments/preview.html",
		b"<h1>upload</h1>",
	)?;
	let ctx = with_project(&artifact, &dir, Access::ReadWrite)?;
	let ctx = with_design_system(&ctx, &dir, Access::ReadOnly)?;

	// the cwd is the chat root: relative writes land there
	let out = text(execute_tool(&call("bash", json!({"command": "echo root > cwd.txt"})), &ctx)?)?;
	assert!(out.contains("exit code: 0"), "{out}");
	assert!(exists(&dir, "user/workspaces/chat/cwd.txt")?);

	// /project is writable when the chat is not linked to an artifact
	let project_chat = context(&dir, false)?;
	let project_ctx = with_project(&project_chat, &dir, Access::ReadWrite)?;
	let out = text(execute_tool(
		&call(
			"bash",
			json!({"command": "cat /project/notes.txt && echo more >> /project/notes.txt"}),
		),
		&project_ctx,
	)?)?;
	assert!(out.contains("project"), "{out}");
	assert!(out.contains("exit code: 0"), "{out}");
	assert_eq!(
		std::fs::read_to_string(format!("{}/user/projects/shared/notes.txt", dir.path_str()))?,
		"project\nmore\n"
	);

	// /artifact is writable, and /design_system is read-only from a design
	let out = text(execute_tool(
		&call(
			"bash",
			json!({"command": "cat /artifact/index.html && echo new > /artifact/from-bash.txt && cat /design_system/tokens.css"}),
		),
		&ctx,
	)?)?;
	assert!(out.contains("<h1>design</h1>"), "{out}");
	assert!(out.contains(":root{}"), "{out}");
	assert!(out.contains("exit code: 0"), "{out}");
	assert!(exists(&dir, "user/artifacts/design/from-bash.txt")?);
	let out = text(execute_tool(
		&call("bash", json!({"command": "touch /design_system/nope 2>&1"})),
		&ctx,
	)?)?;
	assert!(!out.contains("exit code: 0"), "{out}");

	// /attachments is read-only at its virtual path and through the real path
	// inside the writable chat root (relative ./attachments too)
	let out = text(execute_tool(
		&call("bash", json!({"command": "cat /attachments/preview.html"})),
		&ctx,
	)?)?;
	assert!(out.contains("<h1>upload</h1>"), "{out}");
	for command in [
		"touch /attachments/nope 2>&1",
		"touch ./attachments/nope 2>&1",
		"touch attachments/nope 2>&1",
	] {
		let out = text(execute_tool(&call("bash", json!({"command": command})), &ctx)?)?;
		assert!(!out.contains("exit code: 0"), "{command}: {out}");
	}
	assert!(!exists(&dir, "user/workspaces/chat/attachments/nope")?);
	Ok(())
}

#[test]
fn bash_mounts_project_readonly_in_an_artifact_chat_when_bwrap_is_available() -> Result<()> {
	if !sandbox::available() {
		return Ok(());
	}
	let dir = TestDir::named("frammy-chat-tools-test-bash-project")?;
	let artifact = context(&dir, true)?;
	write_test_file(&dir.path_str(), "user/projects/shared/notes.txt", b"project\n")?;
	let ctx = with_project(&artifact, &dir, Access::ReadOnly)?;

	let out =
		text(execute_tool(&call("bash", json!({"command": "cat /project/notes.txt"})), &ctx)?)?;
	assert!(out.contains("project\n"), "{out}");

	// the project folder is read-only inside the sandbox: the write is
	// refused as a formatted result (a failed command is not a tool error)
	let out =
		text(execute_tool(&call("bash", json!({"command": "touch /project/nope 2>&1"})), &ctx)?)?;
	assert!(!out.contains("exit code: 0"), "{out}");
	Ok(())
}

#[test]
fn bash_reports_a_timeout_as_a_tool_error() -> Result<()> {
	if !sandbox::available() {
		return Ok(());
	}
	let dir = TestDir::named("frammy-chat-tools-test-bash-timeout-run")?;
	let ctx = context(&dir, false)?;

	let out = tool_error(execute_tool(
		&call("bash", json!({"command": "sleep 30", "timeout": 1})),
		&ctx,
	))?;
	assert!(out.contains("timed out"), "{out}");
	Ok(())
}

#[test]
fn saving_memory_is_refused_but_reading_works_in_a_private_chat() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-private-memory")?;
	let mut ctx = context(&dir, false)?;
	ctx.conversation_private = crate::core::models::chat::conversations::Private::new(true);
	write_test_file(&dir.path_str(), "user/memories/profile.md", b"Name: Sam")?;

	let message = tool_error(execute_tool(
		&call("save_memory", json!({"path": "profile.md", "content": "Name: Sam"})),
		&ctx,
	))?;
	assert!(message.contains("cannot be saved from a private chat"), "{message}");

	// reading is one-way and leaks nothing, so it works
	let out = text(execute_tool(&call("read_memory", json!({"path": "profile.md"})), &ctx)?)?;
	assert!(out.contains("Name: Sam"), "{out}");
	Ok(())
}

/// Seeds one conversation row for `user` (`private` = 1 for the target).
fn seed_conversation(db: &Database, user: &UserId, private: bool) -> Result<ConversationId> {
	let id = ConversationId::new();
	db.execute(
		crate::repository::schemas::CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text(String::new()),
			DbValue::Text("openrouter".to_string()),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Integer(private as i64),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
			DbValue::Text("2026-05-30T00:00:00+00:00".to_string()),
		],
	)?;
	Ok(id)
}

#[test]
fn chat_read_refuses_a_private_conversation_from_another_chat() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-private-read")?;
	let ctx_dir = TestDir::named("frammy-chat-tools-test-private-read-workspace")?;

	let db_path = crate::core::models::filesystem::SafePath::new(
		dir.path().join("store.db").to_string_lossy().as_ref(),
	)?;
	let key_path = crate::core::models::filesystem::SafePath::new(
		dir.path().join("store.key").to_string_lossy().as_ref(),
	)?;
	let db = Database::open(&db_path, &key_path)?;
	let user = seed_user(&db, UserId::new());
	let current = seed_conversation(&db, &user, false)?;
	let private = seed_conversation(&db, &user, true)?;

	let mut ctx = context(&ctx_dir, false)?;
	ctx.db = Some(std::sync::Arc::new(db));
	ctx.user_id = user;
	ctx.conversation_id = current;

	// another chat's private conversation reads as refused to the model
	let message = tool_error(execute_tool(
		&call("chat_read", json!({"conversation_id": private.to_string(), "limit": 5})),
		&ctx,
	))?;
	assert!(message.contains("cannot be read from here"), "{message}");

	// its own conversation still reads (the model may re-read its history)
	let out = text(execute_tool(
		&call("chat_read", json!({"conversation_id": current.to_string(), "limit": 5})),
		&ctx,
	)?)?;
	assert!(out.contains(&format!("Conversation {current}")), "{out}");
	Ok(())
}

// --- Design system mount ---

#[test]
fn design_system_mount_is_reachable_and_read_only_in_a_design_chat() -> Result<()> {
	let dir = TestDir::named("frammy-chat-tools-test-read-linked")?;
	let ctx = with_design_system(&context(&dir, true)?, &dir, Access::ReadOnly)?;
	write_under(&dir, "user/artifacts/system/tokens.css", b":root { --brand: 1px; }")?;

	// the linked design system reads through /design_system
	let out =
		text(execute_tool(&call("read_file", json!({"path": "design_system/tokens.css"})), &ctx)?)?;
	assert!(out.contains("--brand"), "{out}");

	// writes into the linked design system are refused
	let message = tool_error(execute_tool(
		&call("write_file", json!({"path": "design_system/tokens.css", "content": "overwritten"})),
		&ctx,
	))?;
	assert!(message.contains("read-only"), "{message}");

	// traversal out of the mount is rejected at argument parse time
	let err = execute_tool(&call("read_file", json!({"path": "../artifact/index.html"})), &ctx);
	assert!(matches!(err, Err(Error::Chat(_))));

	// a missing file errors clearly
	let message = tool_error(execute_tool(
		&call("read_file", json!({"path": "design_system/missing.css"})),
		&ctx,
	))?;
	assert!(message.contains("does not exist"), "{message}");

	// a design-system chat owns its writable /design_system folder
	let own_context = with_design_system(&context(&dir, false)?, &dir, Access::ReadWrite)?;
	execute_tool(
		&call(
			"write_file",
			json!({"path": "design_system/added.css", "content": "a { color: red; }"}),
		),
		&own_context,
	)?;
	assert!(exists(&dir, "user/artifacts/system/added.css")?);
	Ok(())
}
