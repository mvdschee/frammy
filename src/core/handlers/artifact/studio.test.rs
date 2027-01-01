use super::{
	StitchedCard, StudioCard, StudioGroup, StudioName, StudioSummary, StudioTitle, extract_card,
	load_studio_document, parse_manifest, render_studio, scope_css, split_head_body,
};
use crate::{
	Result,
	core::{
		handlers::artifact::artifacts::{artifact_dir, create_artifact},
		models::{
			artifact::artifacts::{
				ArtifactKind, ArtifactTitle, CreateArtifactPayload, PreviewMediaType,
			},
			auth::UserId,
			config::{DataDir, StorageLimits},
			filesystem::SafePath,
		},
	},
	repository::db::Database,
	utils::{TestDir, seed_user, write_test_file},
};

fn open_store(name: &str) -> Result<(Database, DataDir, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	let data_dir = DataDir::try_new(&dir_str)?;
	Ok((db, data_dir, dir))
}

const STORE_DB_FILE: &str = crate::config::STORE_DB_FILE;
const STORE_KEY_FILE: &str = crate::config::STORE_KEY_FILE;

fn create_design_system(
	db: &Database,
	data_dir: &DataDir,
	user: UserId,
	title: &str,
) -> Result<(crate::core::models::artifact::artifacts::ArtifactId, String)> {
	let artifact = create_artifact(
		db,
		data_dir,
		&StorageLimits::defaults(),
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new(title)?,
			kind: ArtifactKind::DesignSystem,
		},
	)?;
	let folder = artifact_dir(data_dir, user, artifact.id)?;
	let path = folder.as_ref().as_str().to_string();
	Ok((artifact.id, path))
}

fn manifest_json() -> String {
	serde_json::json!({
		"name": "Brand",
		"cards": [
			{ "file": "index.html", "title": "Overview", "group": "Overview", "summary": "The system" },
			{ "file": "preview/actions.html", "title": "Actions", "group": "Foundations", "summary": "Buttons" },
			{ "file": "components/Button/preview.html", "title": "Button", "group": "Foundations" },
			{ "file": "preview/missing.html", "title": "Missing", "group": "Foundations" }
		]
	})
	.to_string()
}

fn write_fixture(folder: &str) -> Result<()> {
	write_test_file(folder, "manifest.json", manifest_json().as_bytes())?;
	write_test_file(folder, "tokens.css", b":root { --paper: #efeeea; }")?;
	write_test_file(folder, "components/bundle.css", b".button { color: red; }")?;
	write_test_file(folder, "components/bundle.js", b"window.MVDS = {};")?;
	write_test_file(
		folder,
		"index.html",
		b"<!doctype html><html><head><link rel=\"stylesheet\" href=\"tokens.css\"></head>\
			<body><h1>Overview</h1><img src=\"shot.png\" alt=\"\"></body></html>",
	)?;
	write_test_file(
		folder,
		"preview/actions.html",
		b"<!doctype html><html><head>\
			<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Inter&amp;display=swap\">\
			<link rel=\"stylesheet\" href=\"../tokens.css\">\
			<link rel=\"stylesheet\" href=\"../components/bundle.css\">\
			<style>html,body{margin:0;background:var(--paper)}.wrap{padding:24px}@media (min-width: 40em){.wrap{padding:40px}}@keyframes spin{to{transform:rotate(1turn)}}</style>\
			</head><body><div class=\"wrap\"><button class=\"button\">Copy</button></div>\
			<script src=\"../components/bundle.js\"></script></body></html>",
	)?;
	write_test_file(
		folder,
		"components/Button/preview.html",
		b"<!doctype html><html><head>\
			<link rel=\"stylesheet\" href=\"../../tokens.css\">\
			<link rel=\"stylesheet\" href=\"../bundle.css\">\
			<style>html,body{margin:0}.p{padding:24px}</style>\
			</head><body><div class=\"p\"><button class=\"button\">Copy</button>\
			<img src=\"./icon.png\" srcset=\"./icon.png 2x\">\
			<script>window.MVDS && console.log('ok');</script>\
			<script src=\"../bundle.js\"></script></body></html>",
	)?;
	Ok(())
}

#[test]
fn manifest_keeps_only_usable_cards() {
	let parsed = parse_manifest(
		&serde_json::json!({
			"name": "  Brand  ",
			"cards": [
				{ "file": "./preview/a.html", "title": "A", "group": "G", "summary": "s" },
				{ "file": "  ", "title": "No file" },
				{ "file": "../escape.html", "title": "Escape" },
				{ "file": "b.html", "title": "  " },
				{ "file": "c.html", "title": "C" }
			]
		})
		.to_string(),
	)
	.expect("manifest parses");
	assert_eq!(parsed.name.as_deref().map(String::as_str), Some("Brand"));
	assert_eq!(parsed.cards.len(), 2);
	assert_eq!(parsed.cards[0].file.as_str(), "preview/a.html");
	assert_eq!(parsed.cards[0].title.as_str(), "A");
	// a card without a group uses its title as the group
	assert_eq!(parsed.cards[1].group.as_str(), "C");
	assert!(parse_manifest("{}").is_none());
}

#[test]
fn scopes_card_styles_to_their_section() {
	let css = ".wrap{padding:24px}\
		html,body{margin:0}\
		body{background:var(--paper)}\
		:root{--x:1px}\
		.p:hover>.btn{color:red}\
		@media (min-width: 40em){.wrap{padding:40px}}\
		@keyframes spin{to{transform:rotate(1turn)}}\
		@font-face{font-family:X;src:url(x.woff)}";
	let scoped = scope_css(css, "#ds-section-1", "#ds-section-1 .ds-card-body");
	assert!(scoped.contains("#ds-section-1 .wrap {padding:24px}"));
	assert!(scoped.contains("#ds-section-1 .ds-card-body {margin:0}"));
	assert!(scoped.contains("#ds-section-1 .ds-card-body {background:var(--paper)}"));
	assert!(scoped.contains("#ds-section-1 .ds-card-body {--x:1px}"));
	assert!(scoped.contains("#ds-section-1 .p:hover>.btn {color:red}"));
	assert!(scoped.contains("@media (min-width: 40em) {"));
	assert!(scoped.contains("#ds-section-1 .wrap {padding:40px}"));
	assert!(scoped.contains("@keyframes spin {\nto{transform:rotate(1turn)}}"));
	assert!(scoped.contains("@font-face {\nfont-family:X;src:url(x.woff)}"));
	assert!(!scoped.contains("\nhtml"));
}

#[test]
fn card_extraction_resolves_assets_and_body_urls() {
	let html = "<!doctype html><html><head>\
		<title>Card</title>\
		<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Inter&amp;display=swap\">\
		<link rel=\"stylesheet\" href=\"https://cdn.example.com/x.css\">\
		<link rel=\"stylesheet\" href=\"../../tokens.css\">\
		<style>html,body{margin:0}</style>\
		</head><body>\
		<img src=\"./icon.png\" srcset=\"./icon.png 2x, ./big.png 3x\">\
		<a href=\"../other.html#top\">next</a>\
		<a href=\"#section\">anchor</a>\
		<script src=\"../bundle.js\"></script>\
		<script>console.log('inline')</script>\
		</body></html>";
	let parts = extract_card(html, "components/Button");
	assert_eq!(
		parts.links,
		vec![
			"https://fonts.googleapis.com/css2?family=Inter&display=swap".to_string(),
			"tokens.css".to_string(),
		]
	);
	assert_eq!(parts.styles, vec!["html,body{margin:0}".to_string()]);
	assert_eq!(parts.scripts, vec!["components/bundle.js".to_string()]);
	assert_eq!(parts.inline_scripts, vec!["console.log('inline')".to_string()]);
	assert!(parts.body.contains("src=\"components/Button/icon.png\""));
	assert!(
		parts
			.body
			.contains("srcset=\"components/Button/icon.png 2x, components/Button/big.png 3x\"")
	);
	assert!(parts.body.contains("href=\"components/other.html#top\""));
	assert!(parts.body.contains("href=\"#section\""));
	assert!(!parts.body.contains("<script"));
	assert!(!parts.body.contains("<style"));
}

#[test]
fn head_and_body_split_handles_fragments() {
	let (head, body) = split_head_body("<div>fragment</div>");
	assert!(head.is_empty());
	assert_eq!(body, "<div>fragment</div>");

	let (head, body) = split_head_body(
		"<html><head><title>x</title></head><body class=\"a\"><p>hi</p></body></html>",
	);
	assert!(head.contains("<title>x</title>"));
	assert_eq!(body, "<p>hi</p>");
}

#[test]
fn stitches_cards_into_one_document() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-studio-test-stitch")?;
	let user = seed_user(&db, UserId::new());
	let (artifact_id, folder) = create_design_system(&db, &data_dir, user, "Horizon")?;
	write_fixture(&folder)?;

	let file = load_studio_document(&db, &data_dir, user, artifact_id)?;
	assert_eq!(file.media_type, PreviewMediaType::Html);
	let document = String::from_utf8(file.bytes).unwrap();

	// every usable card is a section, in manifest order, the missing one skipped
	let overview = document.find("id=\"ds-section-0\"").expect("overview section");
	let actions = document.find("id=\"ds-section-1\"").expect("actions section");
	let button = document.find("id=\"ds-section-2\"").expect("button section");
	assert!(overview < actions && actions < button);
	assert!(!document.contains("ds-section-3"));
	assert!(document.contains("<h2 class=\"ds-section-title\">Actions</h2>"));
	assert!(document.contains("<p class=\"ds-section-summary\">Buttons</p>"));

	// shared assets are emitted once even though several cards need them
	assert_eq!(document.matches("href=\"tokens.css\"").count(), 1);
	assert_eq!(document.matches("href=\"components/bundle.css\"").count(), 1);
	assert_eq!(document.matches("src=\"components/bundle.js\"").count(), 1);
	assert_eq!(
		document.matches("https://fonts.googleapis.com/css2?family=Inter&amp;display=swap").count(),
		1
	);

	// card styles are scoped per section
	assert!(document.contains("#ds-section-1 .wrap {padding:24px}"));
	assert!(document.contains("#ds-section-1 .ds-card-body {margin:0"));
	assert!(document.contains("#ds-section-2 .p {padding:24px}"));

	// nav carries the groups and card titles, behind a small-width contents menu
	assert!(document.contains("<span class=\"ds-nav-group\">Foundations</span>"));
	assert!(document.contains("<a class=\"ds-nav-item\" href=\"#ds-section-2\">Button</a>"));
	assert!(document.contains("aria-controls=\"ds-nav\""));
	assert!(document.contains("<nav class=\"ds-nav\" id=\"ds-nav\""));
	assert!(document.contains("<span class=\"ds-bar-count\">3</span>"));
	assert!(document.contains("<span class=\"ds-bar-current\">Overview</span>"));

	// inline card scripts run after the shared scripts
	let bundle = document.find("src=\"components/bundle.js\"").expect("bundle script");
	let inline = document.find("console.log('ok');").expect("inline script");
	assert!(bundle < inline);
	Ok(())
}

#[test]
fn falls_back_to_index_without_a_manifest() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-studio-test-fallback")?;
	let user = seed_user(&db, UserId::new());
	let (artifact_id, folder) = create_design_system(&db, &data_dir, user, "Horizon")?;
	write_test_file(&folder, "index.html", b"<!doctype html><h1>plain</h1>")?;

	let file = load_studio_document(&db, &data_dir, user, artifact_id)?;
	let document = String::from_utf8(file.bytes).unwrap();
	assert!(document.contains("plain"));
	Ok(())
}

#[test]
fn escapes_manifest_text_in_the_shell() {
	let card = StitchedCard {
		title: StudioTitle("<b>Title</b>".to_string()),
		group: StudioGroup("Group".to_string()),
		summary: Some(StudioSummary("a & b".to_string())),
		links: vec![],
		styles: vec![],
		scripts: vec![],
		inline_scripts: vec![],
		body: "<p>body</p>".to_string(),
	};
	let document = render_studio(&StudioName("Brand <x>".to_string()), &[card]);
	assert!(document.contains("<title>Brand &lt;x&gt;</title>"));
	assert!(document.contains("&lt;b&gt;Title&lt;/b&gt;"));
	assert!(document.contains("a &amp; b"));
	assert!(document.contains("<p>body</p>"));
}

#[test]
fn manifest_card_type_keeps_manifest_file_relative() {
	// sanity: the parsed card file is a validated relative path, so a
	// traversal entry can never reach the file read
	let card = StudioCard {
		file: crate::core::handlers::filesystem::validate_relative("preview/a.html").unwrap(),
		title: StudioTitle("A".to_string()),
		group: StudioGroup("G".to_string()),
		summary: None,
	};
	assert_eq!(card.file.as_str(), "preview/a.html");
}

#[test]
fn nav_and_sections_share_the_grouped_order() {
	let card = |title: &str, group: &str| StitchedCard {
		title: StudioTitle(title.to_string()),
		group: StudioGroup(group.to_string()),
		summary: None,
		links: vec![],
		styles: vec![],
		scripts: vec![],
		inline_scripts: vec![],
		body: String::new(),
	};
	let cards = [
		card("Overview", "Overview"),
		card("Actions", "Actions"),
		card("Charts", "Charts"),
		card("Button", "Actions"),
	];
	let document = render_studio(&StudioName("Brand".to_string()), &cards);

	let sequence = |marker: &str| -> Vec<usize> {
		document
			.match_indices(marker)
			.filter_map(|(at, _)| {
				let rest = &document[at + marker.len()..];
				rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
			})
			.collect()
	};
	let nav = sequence("href=\"#ds-section-");
	let sections = sequence("id=\"ds-section-");
	// walking the nav walks the page: same order, no back-and-forth
	assert_eq!(nav, sections);
	// Button's group (Actions) pulls it next to Actions, ahead of Charts
	assert_eq!(sections, vec![0, 1, 2, 3]);
	let button = document.find("id=\"ds-section-2\"").unwrap();
	assert!(document[button..].contains(">Button</h2>"));
	// one heading per group
	assert_eq!(document.matches("ds-nav-group\">Actions<").count(), 1);
	let actions_group = document.find("ds-nav-group\">Actions<").unwrap();
	let button_item = document.find("href=\"#ds-section-2\">Button<").unwrap();
	let charts_group = document.find("ds-nav-group\">Charts<").unwrap();
	assert!(actions_group < button_item && button_item < charts_group);
}
