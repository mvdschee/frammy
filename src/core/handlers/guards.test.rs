//! Source-level guardrails for the account-storage and tool-image boundaries.
//! A new handler or tool cannot bypass the shared storage guard or construct
//! raw tool-image output without this test failing CI.

use std::{
	fs,
	path::{Path, PathBuf},
};

const SELF_PATH: &str = "src/core/handlers/guards.test.rs";
const TOOL_IMAGE_MODEL_PATH: &str = "src/core/models/chat/conversations.rs";

const STD_FS_MUTATORS: &[&str] = &[
	"std::fs::write(",
	"std::fs::create_dir(",
	"std::fs::create_dir_all(",
	"std::fs::remove_file(",
	"std::fs::remove_dir(",
	"std::fs::remove_dir_all(",
	"std::fs::rename(",
	"std::fs::copy(",
	"std::fs::hard_link(",
	"std::fs::set_permissions(",
	"std::fs::File::create(",
	"std::fs::OpenOptions",
	"fs::write(",
	"fs::create_dir(",
	"fs::create_dir_all(",
	"fs::remove_file(",
	"fs::remove_dir(",
	"fs::remove_dir_all(",
	"fs::rename(",
	"fs::copy(",
	"fs::hard_link(",
	"fs::set_permissions(",
	"fs::File::create(",
	"fs::OpenOptions",
];

/// Direct `std::fs` mutations are allowed only in the test scratch helper;
/// production account writes go through the confined filesystem/storage layer.
const STD_FS_ALLOWED_FILES: &[&str] = &["src/utils.rs"];

const CONFINED_MUTATORS: &[&str] = &[
	".write_atomic(",
	".create_new(",
	".create_dir_all(",
	".rename(",
	".remove_file(",
	".remove_dir_all(",
	".remove_dir(",
	".remove_empty_dir(",
	".set_file_permissions(",
	".open_or_create_trusted(",
];

/// Direct confined mutation methods are allowed only in the filesystem layer,
/// the shared storage guard, and the system-temp screenshot scratch dir (which
/// is not account storage).
const CONFINED_ALLOWED_FILES: &[&str] = &[
	"src/core/handlers/filesystem/mod.rs",
	"src/core/handlers/filesystem/confined.rs",
	"src/core/handlers/storage.rs",
	"src/services/screenshot.rs",
];

fn manifest_root() -> PathBuf {
	PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn relative_path(path: &Path) -> String {
	path.strip_prefix(manifest_root()).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn source_files(dir: &Path, out: &mut Vec<PathBuf>) {
	let entries = fs::read_dir(dir).expect("read source directory");
	for entry in entries {
		let path = entry.expect("source entry").path();
		if path.is_dir() {
			source_files(&path, out);
		} else if path.extension().is_some_and(|ext| ext == "rs") {
			out.push(path);
		}
	}
}

fn lines_with_matches(
	relative: &str,
	contents: &str,
	patterns: &[&str],
) -> Vec<(String, usize, String)> {
	let mut hits = Vec::new();
	for (index, line) in contents.lines().enumerate() {
		let trimmed = line.trim_start();
		if trimmed.starts_with("//") {
			continue;
		}
		if patterns.iter().any(|pattern| line.contains(pattern)) {
			hits.push((relative.to_string(), index + 1, line.trim().to_string()));
		}
	}
	hits
}

fn format_hits(rule: &str, hits: &[(String, usize, String)]) -> String {
	let rendered = hits
		.iter()
		.map(|(file, line, text)| format!("  {file}:{line}: {text}"))
		.collect::<Vec<_>>()
		.join("\n");
	format!("{rule}\n{rendered}")
}

#[test]
fn production_code_does_not_bypass_the_confined_storage_guard() {
	let mut files = Vec::new();
	source_files(&manifest_root().join("src"), &mut files);

	let mut std_fs_hits = Vec::new();
	let mut confined_hits = Vec::new();
	for path in &files {
		let relative = relative_path(path);
		if relative == SELF_PATH || relative.ends_with(".test.rs") {
			continue;
		}
		let contents = fs::read_to_string(path).expect("read source file");
		if !STD_FS_ALLOWED_FILES.contains(&relative.as_str()) {
			std_fs_hits.extend(lines_with_matches(&relative, &contents, STD_FS_MUTATORS));
		}
		if !CONFINED_ALLOWED_FILES.contains(&relative.as_str()) {
			confined_hits.extend(lines_with_matches(&relative, &contents, CONFINED_MUTATORS));
		}
	}
	assert!(
		std_fs_hits.is_empty(),
		"{}",
		format_hits(
			"use confined filesystem/storage helpers instead of std::fs mutations:",
			&std_fs_hits
		)
	);
	assert!(
		confined_hits.is_empty(),
		"{}",
		format_hits(
			"account storage mutations must go through UserStorage/StorageGuard:",
			&confined_hits
		)
	);
}

#[test]
fn production_code_is_chrome_only_and_keeps_the_browser_sandbox() {
	let mut files = Vec::new();
	source_files(&manifest_root().join("src"), &mut files);

	let mut hits = Vec::new();
	for path in &files {
		let relative = relative_path(path);
		if relative == SELF_PATH || relative.ends_with(".test.rs") {
			continue;
		}
		let contents = fs::read_to_string(path).expect("read source file");
		for (index, line) in contents.lines().enumerate() {
			if line.to_ascii_lowercase().contains("ladybird") || line.contains("--no-sandbox") {
				hits.push((relative.clone(), index + 1, line.trim().to_string()));
			}
		}
	}
	assert!(
		hits.is_empty(),
		"{}",
		format_hits("render_preview stays Chrome-only and never disables Chrome's sandbox:", &hits)
	);
}

#[test]
fn tools_only_emit_images_through_the_validated_tool_image_constructor() {
	let mut files = Vec::new();
	source_files(&manifest_root().join("src"), &mut files);

	let mut raw_variant_hits = Vec::new();
	let mut raw_struct_hits = Vec::new();
	for path in &files {
		let relative = relative_path(path);
		if relative == SELF_PATH {
			continue;
		}
		let contents = fs::read_to_string(path).expect("read source file");
		for (index, line) in contents.lines().enumerate() {
			if line.trim_start().starts_with("//") {
				continue;
			}
			let compact: String = line.chars().filter(|ch| !ch.is_whitespace()).collect();
			if compact.contains("ToolOutput::Image{") {
				raw_variant_hits.push((relative.clone(), index + 1, line.trim().to_string()));
			}
			if relative != TOOL_IMAGE_MODEL_PATH && compact.contains("ToolImage{") {
				raw_struct_hits.push((relative.clone(), index + 1, line.trim().to_string()));
			}
		}
	}
	assert!(
		raw_variant_hits.is_empty(),
		"{}",
		format_hits(
			"ToolOutput::Image must carry a validated ToolImage value, not raw fields:",
			&raw_variant_hits
		)
	);
	assert!(
		raw_struct_hits.is_empty(),
		"{}",
		format_hits("ToolImage construction belongs in ToolImage::try_new:", &raw_struct_hits)
	);
}

#[test]
fn api_routes_are_registered_through_the_policy_macro() {
	// One `.route(` in the macro definition, one for the unversioned
	// `/healthcheck`; API routes must use the `routes!` macro so both the
	// rate tier and body limit come from the single policy table.
	let contents = fs::read_to_string(manifest_root().join("src/services/web/routes/mod.rs"))
		.expect("read routes module");
	let count = contents
		.lines()
		.filter(|line| !line.trim_start().starts_with("//"))
		.filter(|line| line.contains(".route("))
		.count();
	assert_eq!(
		count, 2,
		"register API routes with the routes! macro so the policy table always supplies tier + body limit"
	);
}

#[test]
fn ordinary_model_listing_is_read_only_and_pricing_refresh_is_admin_only() {
	let handlers =
		fs::read_to_string(manifest_root().join("src/services/web/handlers/instance_settings.rs"))
			.expect("read instance settings handlers");
	let get_start = handlers.find("pub async fn list_models_handler").expect("GET handler");
	let refresh_start =
		handlers.find("pub async fn refresh_models_handler").expect("refresh handler");
	let verify_start = handlers.find("pub async fn verify_models_handler").expect("verify handler");
	assert!(get_start < refresh_start && refresh_start < verify_start, "handler order guard");
	let get_body = &handlers[get_start..refresh_start];
	assert!(
		!get_body.contains("seed_pricing"),
		"ordinary model listing must not write the shared pricing table"
	);
	let refresh_body = &handlers[refresh_start..verify_start];
	assert!(
		refresh_body.contains("seed_pricing"),
		"the explicit refresh action must seed selected published rates"
	);

	let routes = fs::read_to_string(manifest_root().join("src/services/web/routes/mod.rs"))
		.expect("read routes");
	let admin_start = routes.find("pub fn admin_routes").expect("admin routes");
	let router_start = routes.find("pub fn router").expect("router");
	let admin_body = &routes[admin_start..router_start];
	assert!(
		admin_body.contains("post \"/admin/providers/{provider}/models/refresh\" =>"),
		"model refresh must be registered in the admin-only route group"
	);
	let protected_start = routes.find("pub fn provider_routes").expect("provider routes");
	let user_routes_start = routes.find("pub fn user_routes").expect("user routes");
	let protected_body = &routes[protected_start..user_routes_start];
	assert!(
		!protected_body.contains("models/refresh"),
		"model refresh must never be exposed on the protected (non-admin) group"
	);
}
