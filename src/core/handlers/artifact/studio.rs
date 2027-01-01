//! Studio document: one stitched HTML page for a design system's preview
//! iframe. Reads the artifact's `manifest.json`, renders every listed card
//! page as a section of a single scrolling document with a section nav, and
//! emits each shared stylesheet and script once. The preview iframe therefore
//! loads one document instead of one frame per card, and stops refetching the
//! shared assets for every card.

use super::artifacts::{PreviewFile, artifact_dir, load_owned_artifact, load_preview_file};
use crate::{
	Result,
	core::{
		handlers::filesystem,
		models::{
			artifact::artifacts::{ArtifactId, PreviewMediaType},
			auth::UserId,
			config::DataDir,
			filesystem::RelativePath,
		},
	},
	newtype,
	repository::db::Database,
};
use serde_json::Value;

/// Reserved preview path that serves the stitched studio document. Never a
/// real artifact file: the preview route intercepts it before file lookup.
pub const STUDIO_DOCUMENT_PATH: &str = "__studio.html";

/// The index the studio stitches from.
const MANIFEST_FILE: &str = "manifest.json";
/// Largest `manifest.json` read.
const MANIFEST_MAX_BYTES: u64 = 256 * 1024;
/// Cards stitched into one document; entries past this are ignored.
const STUDIO_MAX_CARDS: usize = 64;
/// Largest single card page read into the stitched document.
const STUDIO_CARD_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Size budget for the assembled document; cards past it are dropped.
const STUDIO_MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

const MANIFEST_NAME_MAX_CHARS: usize = 120;
const CARD_TITLE_MAX_CHARS: usize = 120;
const CARD_SUMMARY_MAX_CHARS: usize = 400;

newtype!(
	/// The design system's name from `manifest.json`, or the artifact's title
	/// when the manifest has none.
	StudioName(String),
	derive(Eq)
);

impl StudioName {
	fn try_new(raw: &str) -> Option<Self> {
		bounded_trimmed(raw, MANIFEST_NAME_MAX_CHARS).map(Self)
	}
}

newtype!(
	/// One card's title: the section heading and the nav label.
	StudioTitle(String),
	derive(Eq)
);

impl StudioTitle {
	fn try_new(raw: &str) -> Option<Self> {
		bounded_trimmed(raw, CARD_TITLE_MAX_CHARS).map(Self)
	}
}

newtype!(
	/// The nav group a card belongs to; cards keep manifest order, grouped in
	/// first-appearance order.
	StudioGroup(String),
	derive(Eq)
);

impl StudioGroup {
	fn try_new(raw: &str) -> Option<Self> {
		bounded_trimmed(raw, CARD_TITLE_MAX_CHARS).map(Self)
	}
}

newtype!(
	/// One line under a card's section heading.
	StudioSummary(String),
	derive(Eq)
);

impl StudioSummary {
	fn try_new(raw: &str) -> Option<Self> {
		bounded_trimmed(raw, CARD_SUMMARY_MAX_CHARS).map(Self)
	}
}

/// Trims, rejects empty, and cuts to `max_chars` on a character boundary.
fn bounded_trimmed(raw: &str, max_chars: usize) -> Option<String> {
	let trimmed = raw.trim();
	if trimmed.is_empty() {
		return None;
	}
	match trimmed.char_indices().nth(max_chars) {
		Some((cut, _)) => Some(trimmed[..cut].trim_end().to_string()),
		None => Some(trimmed.to_string()),
	}
}

/// One card of the manifest: the page to stitch and its heading.
struct StudioCard {
	file: RelativePath,
	title: StudioTitle,
	group: StudioGroup,
	summary: Option<StudioSummary>,
}

/// The parsed `manifest.json`, tolerant the same way the old frontend reader
/// was: entries without a usable file and title are skipped.
struct StudioManifest {
	name: Option<StudioName>,
	cards: Vec<StudioCard>,
}

fn parse_manifest(raw: &str) -> Option<StudioManifest> {
	let value: Value = serde_json::from_str(raw).ok()?;
	let object = value.as_object()?;
	let name = object.get("name").and_then(Value::as_str).and_then(StudioName::try_new);
	let entries = object.get("cards")?.as_array()?;

	let mut cards = Vec::new();
	for entry in entries {
		if cards.len() >= STUDIO_MAX_CARDS {
			break;
		}
		let Some(record) = entry.as_object() else {
			continue;
		};
		let Some(file) = record.get("file").and_then(Value::as_str) else {
			continue;
		};
		let file = file.trim().trim_start_matches("./");
		let Ok(file) = filesystem::validate_relative(file) else {
			continue;
		};
		if file.as_str().is_empty() {
			continue;
		}
		let Some(title) =
			record.get("title").and_then(Value::as_str).and_then(StudioTitle::try_new)
		else {
			continue;
		};
		let group = record
			.get("group")
			.and_then(Value::as_str)
			.and_then(StudioGroup::try_new)
			.unwrap_or_else(|| StudioGroup(title.as_str().to_string()));
		let summary =
			record.get("summary").and_then(Value::as_str).and_then(StudioSummary::try_new);
		cards.push(StudioCard {
			file,
			title,
			group,
			summary,
		});
	}
	if cards.is_empty() {
		return None;
	}
	Some(StudioManifest {
		name,
		cards,
	})
}

/// One card's extracted parts: the page's `<body>` markup, its `<style>`
/// blocks, the stylesheet links it needs, and the scripts it runs.
#[derive(Default)]
struct CardParts {
	links: Vec<String>,
	styles: Vec<String>,
	scripts: Vec<String>,
	inline_scripts: Vec<String>,
	body: String,
}

/// One stitched card ready to render: heading plus the extracted page.
struct StitchedCard {
	title: StudioTitle,
	group: StudioGroup,
	summary: Option<StudioSummary>,
	links: Vec<String>,
	styles: Vec<String>,
	scripts: Vec<String>,
	inline_scripts: Vec<String>,
	body: String,
}

/// Studio document for the preview route: `__studio.html`. Serves the
/// stitched page when `manifest.json` names at least one usable card, and
/// otherwise falls back to the plain `index.html` view, so a design system
/// without a manifest behaves like a plain design.
pub fn load_studio_document(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<PreviewFile> {
	let artifact = load_owned_artifact(db, user_id, artifact_id)?;
	let folder = artifact_dir(data_dir, artifact.user_id, artifact.id)?;
	let manifest_path = filesystem::validate_relative(MANIFEST_FILE)?;

	let manifest = filesystem::read_utf8_under(folder.as_ref(), &manifest_path, MANIFEST_MAX_BYTES)
		.ok()
		.and_then(|raw| parse_manifest(&raw));

	let Some(manifest) = manifest else {
		return load_preview_file(db, data_dir, user_id, artifact_id, "");
	};

	let mut cards: Vec<StitchedCard> = Vec::new();
	let mut total_bytes = 0usize;
	for card in &manifest.cards {
		if total_bytes >= STUDIO_MAX_OUTPUT_BYTES {
			break;
		}
		let Ok(html) =
			filesystem::read_utf8_under(folder.as_ref(), &card.file, STUDIO_CARD_MAX_BYTES)
		else {
			continue;
		};
		let parts = extract_card(&html, directory_of(&card.file));
		total_bytes += parts.body.len() + parts.styles.iter().map(String::len).sum::<usize>();
		cards.push(StitchedCard {
			title: StudioTitle(card.title.0.clone()),
			group: StudioGroup(card.group.0.clone()),
			summary: card.summary.as_ref().map(|s| StudioSummary(s.0.clone())),
			links: parts.links,
			styles: parts.styles,
			scripts: parts.scripts,
			inline_scripts: parts.inline_scripts,
			body: parts.body,
		});
	}
	if cards.is_empty() {
		return load_preview_file(db, data_dir, user_id, artifact_id, "");
	}

	let name = manifest.name.unwrap_or_else(|| {
		StudioName::try_new(artifact.title.as_str())
			.unwrap_or_else(|| StudioName("Design system".to_string()))
	});
	let document = render_studio(&name, &cards);
	Ok(PreviewFile {
		bytes: document.into_bytes(),
		media_type: PreviewMediaType::Html,
	})
}

fn directory_of(file: &RelativePath) -> &str {
	match file.as_str().rsplit_once('/') {
		Some((dir, _)) => dir,
		None => "",
	}
}

/// Extracts a card page's `<body>` markup, `<style>` blocks, stylesheet links
/// and scripts. `card_dir` is the file's folder relative to the artifact root,
/// used to resolve its relative URLs.
fn extract_card(html: &str, card_dir: &str) -> CardParts {
	let html = strip_html_comments(html);
	let (head, body) = split_head_body(&html);

	let mut parts = CardParts::default();
	let head = take_links(&head, card_dir, &mut parts.links);
	let head = take_styles(&head, &mut parts.styles);
	let _ = take_scripts(&head, card_dir, &mut parts);

	let body = take_links(&body, card_dir, &mut parts.links);
	let body = take_styles(&body, &mut parts.styles);
	let body = take_scripts(&body, card_dir, &mut parts);
	parts.body = rewrite_body_urls(&body, card_dir);
	parts
}

/// Splits a document into its head part and its body markup. A document with
/// no `<body>` falls back to everything after `</head>` (or the whole input),
/// so fragment-style cards still work.
fn split_head_body(html: &str) -> (String, String) {
	let body_open = find_ci(html, "<body", 0).and_then(|start| {
		let after = start + "<body".len();
		if !tag_boundary(html, after) {
			return None;
		}
		find_tag_close(html, after).map(|close| close + 1)
	});
	match body_open {
		Some(start) => {
			let end = find_ci(html, "</body", start).unwrap_or(html.len());
			(html[..start].to_string(), html[start..end].to_string())
		},
		None => match find_ci(html, "</head", 0)
			.and_then(|start| find_tag_close(html, start).map(|close| close + 1))
		{
			Some(head_close) => (html[..head_close].to_string(), html[head_close..].to_string()),
			None => (String::new(), html.to_string()),
		},
	}
}

// --- Small HTML scanners ---

/// Case-insensitive ASCII search from a byte offset. Matches can only start on
/// ASCII bytes, so the returned index is always a character boundary.
fn find_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
	let hay = haystack.as_bytes();
	let needle = needle.as_bytes();
	if needle.is_empty() || needle.len() > hay.len() || from >= hay.len() {
		return None;
	}
	let last = hay.len() - needle.len();
	let mut i = from;
	while i <= last {
		if hay[i..i + needle.len()].eq_ignore_ascii_case(needle) {
			return Some(i);
		}
		i += 1;
	}
	None
}

/// A tag name ends at whitespace, `>` or `/`.
fn tag_boundary(html: &str, after_name: usize) -> bool {
	match html.as_bytes().get(after_name) {
		None => true,
		Some(b) => b.is_ascii_whitespace() || *b == b'>' || *b == b'/',
	}
}

/// Index of the `>` that closes the tag starting at `from`, skipping `>`
/// inside quoted attribute values.
fn find_tag_close(html: &str, from: usize) -> Option<usize> {
	let bytes = html.as_bytes();
	let mut quote: Option<u8> = None;
	let mut i = from;
	while i < bytes.len() {
		let b = bytes[i];
		match quote {
			Some(q) => {
				if b == q {
					quote = None;
				}
			},
			None => match b {
				b'"' | b'\'' => quote = Some(b),
				b'>' => return Some(i),
				_ => {},
			},
		}
		i += 1;
	}
	None
}

fn strip_html_comments(html: &str) -> String {
	let mut out = String::with_capacity(html.len());
	let mut cursor = 0;
	while let Some(rel) = html[cursor..].find("<!--") {
		let start = cursor + rel;
		out.push_str(&html[cursor..start]);
		match html[start + 4..].find("-->") {
			Some(end) => cursor = start + 4 + end + 3,
			None => return out,
		}
	}
	out.push_str(&html[cursor..]);
	out
}

/// Attribute value of the first attribute named `name` in a tag's attribute
/// text. A bare attribute reads as an empty string.
fn attribute(attrs: &str, name: &str) -> Option<String> {
	let bytes = attrs.as_bytes();
	let mut i = 0;
	while i < bytes.len() {
		while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
			i += 1;
		}
		let name_start = i;
		while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
			i += 1;
		}
		let attr_name = &attrs[name_start..i];
		while i < bytes.len() && bytes[i].is_ascii_whitespace() {
			i += 1;
		}
		if i >= bytes.len() || bytes[i] != b'=' {
			if attr_name.eq_ignore_ascii_case(name) {
				return Some(String::new());
			}
			continue;
		}
		i += 1;
		while i < bytes.len() && bytes[i].is_ascii_whitespace() {
			i += 1;
		}
		if i >= bytes.len() {
			break;
		}
		let value = if bytes[i] == b'"' || bytes[i] == b'\'' {
			let quote = bytes[i];
			i += 1;
			let value_start = i;
			while i < bytes.len() && bytes[i] != quote {
				i += 1;
			}
			let value = attrs[value_start..i].to_string();
			if i < bytes.len() {
				i += 1;
			}
			value
		} else {
			let value_start = i;
			while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
				i += 1;
			}
			attrs[value_start..i].to_string()
		};
		if attr_name.eq_ignore_ascii_case(name) {
			return Some(value);
		}
	}
	None
}

/// Removes void `<link …>` tags, handing each one's attribute text to
/// `on_open`.
fn take_void_tags(html: &str, tag: &str, mut on_open: impl FnMut(&str)) -> String {
	let open_needle = format!("<{tag}");
	let mut out = String::with_capacity(html.len());
	let mut cursor = 0;
	while let Some(rel) = find_ci(html, &open_needle, cursor) {
		let after_name = rel + open_needle.len();
		if !tag_boundary(html, after_name) {
			out.push_str(&html[cursor..after_name]);
			cursor = after_name;
			continue;
		}
		let Some(close) = find_tag_close(html, after_name) else {
			break;
		};
		out.push_str(&html[cursor..rel]);
		on_open(&html[after_name..close]);
		cursor = close + 1;
	}
	out.push_str(&html[cursor..]);
	out
}

/// Removes paired `<tag …>…</tag>` elements, handing the attribute text and
/// inner content to `on_block`. An unclosed open tag leaves the remainder in
/// place.
fn take_paired_tags(html: &str, tag: &str, mut on_block: impl FnMut(&str, &str)) -> String {
	let open_needle = format!("<{tag}");
	let close_needle = format!("</{tag}");
	let mut out = String::with_capacity(html.len());
	let mut cursor = 0;
	while let Some(rel) = find_ci(html, &open_needle, cursor) {
		let after_name = rel + open_needle.len();
		if !tag_boundary(html, after_name) {
			out.push_str(&html[cursor..after_name]);
			cursor = after_name;
			continue;
		}
		let Some(open_close) = find_tag_close(html, after_name) else {
			break;
		};
		let Some(close_start) = find_ci(html, &close_needle, open_close + 1) else {
			break;
		};
		let Some(close_end) = find_tag_close(html, close_start + close_needle.len()) else {
			break;
		};
		out.push_str(&html[cursor..rel]);
		on_block(&html[after_name..open_close], &html[open_close + 1..close_start]);
		cursor = close_end + 1;
	}
	out.push_str(&html[cursor..]);
	out
}

/// Removes `<link rel="stylesheet">` tags, collecting their hrefs.
fn take_links(html: &str, card_dir: &str, links: &mut Vec<String>) -> String {
	take_void_tags(html, "link", |attrs| {
		let rel = attribute(attrs, "rel").unwrap_or_default();
		if !rel.split_whitespace().any(|word| word.eq_ignore_ascii_case("stylesheet")) {
			return;
		}
		let Some(href) = attribute(attrs, "href") else {
			return;
		};
		if let Some(url) = resolve_asset(&href, card_dir) {
			links.push(url);
		}
	})
}

/// Removes `<style>` elements, collecting their contents.
fn take_styles(html: &str, styles: &mut Vec<String>) -> String {
	take_paired_tags(html, "style", |_, inner| {
		let css = inner.trim();
		if !css.is_empty() {
			styles.push(css.to_string());
		}
	})
}

/// Removes `<script>` elements, collecting external sources and inline
/// scripts separately.
fn take_scripts(html: &str, card_dir: &str, parts: &mut CardParts) -> String {
	take_paired_tags(html, "script", |attrs, inner| {
		if let Some(src) = attribute(attrs, "src") {
			if let Some(url) = resolve_asset(&src, card_dir) {
				parts.scripts.push(url);
			}
		} else if !inner.trim().is_empty() {
			parts.inline_scripts.push(inner.trim().to_string());
		}
	})
}

// --- URL resolution ---

/// Whether a URL carries a scheme (`http:`, `data:`, `mailto:` …).
fn has_scheme(value: &str) -> bool {
	let mut chars = value.chars();
	match chars.next() {
		Some(first) if first.is_ascii_alphabetic() => {},
		_ => return false,
	}
	for c in chars {
		if c == ':' {
			return true;
		}
		if !(c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
			return false;
		}
	}
	false
}

/// Resolves a relative URL against a card's folder into an artifact-relative
/// path. Returns `None` when it escapes the artifact root or is empty.
fn resolve_path(raw: &str, card_dir: &str) -> Option<String> {
	let trimmed = raw.trim();
	if trimmed.is_empty() {
		return None;
	}
	let relative = if card_dir.is_empty() {
		trimmed.to_string()
	} else {
		format!("{card_dir}/{trimmed}")
	};
	let relative = relative.trim_start_matches('/');
	let resolved = filesystem::validate_relative(relative).ok()?;
	let path = resolved.as_str().to_string();
	if path.is_empty() {
		None
	} else {
		Some(path)
	}
}

/// Asset URLs the stitched document may load: artifact-relative files, and
/// the Google Fonts stylesheet the preview CSP allows. Everything else is
/// dropped (the CSP would block it anyway).
fn resolve_asset(raw: &str, card_dir: &str) -> Option<String> {
	let value = decode_entities(raw);
	let trimmed = value.trim();
	if trimmed.is_empty() || trimmed.starts_with('#') {
		return None;
	}
	let lower = trimmed.to_ascii_lowercase();
	if lower.starts_with("https://fonts.googleapis.com/") {
		return Some(trimmed.to_string());
	}
	if lower.starts_with("//") || has_scheme(trimmed) {
		return None;
	}
	resolve_path(trimmed, card_dir)
}

fn decode_entities(raw: &str) -> String {
	let mut out = String::with_capacity(raw.len());
	let mut cursor = 0;
	while cursor < raw.len() {
		if raw.as_bytes()[cursor] == b'&'
			&& let Some(rel) = raw[cursor..].find(';')
			&& rel <= 8
		{
			let entity = &raw[cursor + 1..cursor + rel];
			let replacement = match entity {
				"amp" => Some("&"),
				"quot" => Some("\""),
				"apos" | "#39" => Some("'"),
				"lt" => Some("<"),
				"gt" => Some(">"),
				"nbsp" => Some(" "),
				_ => None,
			};
			if let Some(replacement) = replacement {
				out.push_str(replacement);
				cursor += rel + 1;
				continue;
			}
		}
		let ch = raw[cursor..].chars().next().unwrap_or('&');
		out.push(ch);
		cursor += ch.len_utf8();
	}
	out
}

/// Rewrites relative `src`/`href`/`poster`/`srcset` values in body markup so
/// they resolve from the document root instead of the card's folder.
fn rewrite_body_urls(html: &str, card_dir: &str) -> String {
	let bytes = html.as_bytes();
	let mut out = String::with_capacity(html.len());
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] != b'<' {
			let ch = html[i..].chars().next().unwrap_or('<');
			out.push(ch);
			i += ch.len_utf8();
			continue;
		}
		if html[i..].starts_with("<!--") {
			let stop = match html[i + 4..].find("-->") {
				Some(end) => i + 4 + end + 3,
				None => html.len(),
			};
			out.push_str(&html[i..stop]);
			i = stop;
			continue;
		}
		let next = bytes.get(i + 1).copied();
		if matches!(next, Some(b'/') | Some(b'!') | Some(b'?')) {
			let stop = match html[i..].find('>') {
				Some(close) => i + close + 1,
				None => html.len(),
			};
			out.push_str(&html[i..stop]);
			i = stop;
			continue;
		}
		let name_start = i + 1;
		let mut j = name_start;
		while j < bytes.len()
			&& (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b':')
		{
			j += 1;
		}
		if j == name_start {
			out.push('<');
			i += 1;
			continue;
		}
		out.push_str(&html[i..j]);
		while j < bytes.len() {
			let ws_start = j;
			while j < bytes.len() && bytes[j].is_ascii_whitespace() {
				j += 1;
			}
			out.push_str(&html[ws_start..j]);
			if j >= bytes.len() {
				break;
			}
			if bytes[j] == b'>' {
				out.push('>');
				j += 1;
				break;
			}
			if bytes[j] == b'/' {
				out.push('/');
				j += 1;
				continue;
			}
			let attr_start = j;
			while j < bytes.len()
				&& !bytes[j].is_ascii_whitespace()
				&& bytes[j] != b'='
				&& bytes[j] != b'>'
				&& bytes[j] != b'/'
			{
				j += 1;
			}
			if j == attr_start {
				j += 1;
				continue;
			}
			let attr_name = &html[attr_start..j];
			out.push_str(attr_name);
			let ws = j;
			while j < bytes.len() && bytes[j].is_ascii_whitespace() {
				j += 1;
			}
			out.push_str(&html[ws..j]);
			if j >= bytes.len() || bytes[j] != b'=' {
				continue;
			}
			out.push('=');
			j += 1;
			let ws = j;
			while j < bytes.len() && bytes[j].is_ascii_whitespace() {
				j += 1;
			}
			out.push_str(&html[ws..j]);
			if j >= bytes.len() {
				break;
			}
			let (value, quote) = if bytes[j] == b'"' || bytes[j] == b'\'' {
				let quote = bytes[j];
				j += 1;
				let value_start = j;
				while j < bytes.len() && bytes[j] != quote {
					j += 1;
				}
				let value = &html[value_start..j];
				if j < bytes.len() {
					j += 1;
				}
				(value, Some(quote))
			} else {
				let value_start = j;
				while j < bytes.len() && !bytes[j].is_ascii_whitespace() && bytes[j] != b'>' {
					j += 1;
				}
				(&html[value_start..j], None)
			};
			if let Some(quote) = quote {
				out.push(quote as char);
			}
			out.push_str(&rewrite_attribute_value(attr_name, value, card_dir));
			if let Some(quote) = quote {
				out.push(quote as char);
			}
		}
		i = j;
	}
	out
}

fn rewrite_attribute_value(name: &str, value: &str, card_dir: &str) -> String {
	if name.eq_ignore_ascii_case("srcset") {
		return value
			.split(',')
			.map(|candidate| {
				let trimmed = candidate.trim();
				match trimmed.split_once(char::is_whitespace) {
					Some((url, descriptor)) => {
						format!(
							"{} {}",
							rewrite_relative_url(url, card_dir),
							descriptor.trim_start()
						)
					},
					None => rewrite_relative_url(trimmed, card_dir),
				}
			})
			.collect::<Vec<_>>()
			.join(", ");
	}
	if name.eq_ignore_ascii_case("src")
		|| name.eq_ignore_ascii_case("href")
		|| name.eq_ignore_ascii_case("poster")
	{
		return rewrite_relative_url(value, card_dir);
	}
	value.to_string()
}

fn rewrite_relative_url(value: &str, card_dir: &str) -> String {
	let trimmed = value.trim();
	if trimmed.is_empty()
		|| trimmed.starts_with('#')
		|| trimmed.starts_with('/')
		|| trimmed.starts_with("//")
		|| has_scheme(trimmed)
	{
		return value.to_string();
	}
	let (path, suffix) = match trimmed.find(['?', '#']) {
		Some(index) => (&trimmed[..index], &trimmed[index..]),
		None => (trimmed, ""),
	};
	match resolve_path(path, card_dir) {
		Some(resolved) => format!("{resolved}{suffix}"),
		None => value.to_string(),
	}
}

// --- CSS scoping ---

/// Scopes a card's own CSS to its section: `html`/`body`/`:root` rules land
/// on `card_body` (the card's content wrapper), every other selector is
/// prefixed with `scope` (the section id). `@media`-style blocks recurse;
/// `@keyframes`/`@font-face` and other at-rules pass through unchanged.
fn scope_css(css: &str, scope: &str, card_body: &str) -> String {
	let cleaned = strip_css_comments(css);
	let mut out = String::with_capacity(cleaned.len() + 32);
	scope_css_into(&cleaned, scope, card_body, &mut out);
	out
}

fn strip_css_comments(css: &str) -> String {
	let bytes = css.as_bytes();
	let mut out = String::with_capacity(css.len());
	let mut i = 0;
	let mut quote: Option<u8> = None;
	while i < bytes.len() {
		let b = bytes[i];
		if let Some(q) = quote {
			out.push(b as char);
			if b == b'\\' && i + 1 < bytes.len() {
				out.push(bytes[i + 1] as char);
				i += 2;
				continue;
			}
			if b == q {
				quote = None;
			}
			i += 1;
			continue;
		}
		if b == b'"' || b == b'\'' {
			quote = Some(b);
			out.push(b as char);
			i += 1;
			continue;
		}
		if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
			match css[i + 2..].find("*/") {
				Some(end) => i = i + 2 + end + 2,
				None => break,
			}
			continue;
		}
		let ch = css[i..].chars().next().unwrap_or('\0');
		out.push(ch);
		i += ch.len_utf8();
	}
	out
}

fn scope_css_into(css: &str, scope: &str, card_body: &str, out: &mut String) {
	let bytes = css.as_bytes();
	let mut i = 0;
	while i < bytes.len() {
		while i < bytes.len() && bytes[i].is_ascii_whitespace() {
			i += 1;
		}
		if i >= bytes.len() {
			break;
		}
		let start = i;
		let mut paren = 0i32;
		let mut quote: Option<u8> = None;
		let mut terminator = 0u8;
		while i < bytes.len() {
			let b = bytes[i];
			if let Some(q) = quote {
				if b == b'\\' {
					i += 2;
					continue;
				}
				if b == q {
					quote = None;
				}
				i += 1;
				continue;
			}
			match b {
				b'"' | b'\'' => {
					quote = Some(b);
					i += 1;
				},
				b'(' | b'[' => {
					paren += 1;
					i += 1;
				},
				b')' | b']' => {
					paren -= 1;
					i += 1;
				},
				b'{' if paren <= 0 => {
					terminator = b'{';
					break;
				},
				b';' if paren <= 0 => {
					terminator = b';';
					break;
				},
				_ => i += 1,
			}
		}
		let prelude = css[start..i].trim();
		if terminator == 0 {
			break;
		}
		if terminator == b';' {
			i += 1;
			if !prelude.is_empty() {
				out.push_str(prelude);
				out.push_str(";\n");
			}
			continue;
		}
		i += 1;
		let Some(inner_end) = find_css_block_end(css, i) else {
			break;
		};
		let inner = &css[i..inner_end];
		i = inner_end + 1;

		if let Some(rest) = prelude.strip_prefix('@') {
			let at_name: String = rest
				.chars()
				.take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
				.collect::<String>()
				.to_ascii_lowercase();
			let recursing = matches!(
				at_name.as_str(),
				"media" | "supports" | "container" | "layer" | "scope" | "document"
			);
			out.push_str(prelude);
			out.push_str(" {\n");
			if recursing {
				scope_css_into(inner, scope, card_body, out);
			} else {
				out.push_str(inner);
			}
			out.push_str("}\n");
			continue;
		}

		let selectors = scope_selector_list(prelude, scope, card_body);
		if selectors.is_empty() {
			continue;
		}
		out.push_str(&selectors);
		out.push_str(" {");
		out.push_str(inner.trim());
		out.push_str("}\n");
	}
}

/// Index of the `}` matching an already-opened block.
fn find_css_block_end(css: &str, from: usize) -> Option<usize> {
	let bytes = css.as_bytes();
	let mut depth = 1i32;
	let mut quote: Option<u8> = None;
	let mut i = from;
	while i < bytes.len() {
		let b = bytes[i];
		if let Some(q) = quote {
			if b == b'\\' {
				i += 2;
				continue;
			}
			if b == q {
				quote = None;
			}
			i += 1;
			continue;
		}
		match b {
			b'"' | b'\'' => {
				quote = Some(b);
				i += 1;
			},
			b'{' => {
				depth += 1;
				i += 1;
			},
			b'}' => {
				depth -= 1;
				if depth == 0 {
					return Some(i);
				}
				i += 1;
			},
			_ => i += 1,
		}
	}
	None
}

fn scope_selector_list(prelude: &str, scope: &str, card_body: &str) -> String {
	let mut out: Vec<String> = Vec::new();
	for part in split_selectors(prelude) {
		if let Some(selector) = scope_selector(part, scope, card_body) {
			out.push(selector);
		}
	}
	out.join(", ")
}

/// Splits a selector list on top-level commas (not inside `:is(…)` or `[ ]`).
fn split_selectors(prelude: &str) -> Vec<&str> {
	let bytes = prelude.as_bytes();
	let mut out = Vec::new();
	let mut start = 0;
	let mut depth = 0i32;
	let mut quote: Option<u8> = None;
	let mut i = 0;
	while i < bytes.len() {
		let b = bytes[i];
		if let Some(q) = quote {
			if b == q {
				quote = None;
			}
			i += 1;
			continue;
		}
		match b {
			b'"' | b'\'' => quote = Some(b),
			b'(' | b'[' => depth += 1,
			b')' | b']' => depth -= 1,
			b',' if depth <= 0 => {
				out.push(&prelude[start..i]);
				start = i + 1;
			},
			_ => {},
		}
		i += 1;
	}
	out.push(&prelude[start..]);
	out
}

fn scope_selector(selector: &str, scope: &str, card_body: &str) -> Option<String> {
	let sel = selector.trim();
	if sel.is_empty() {
		return None;
	}
	for root in ["html", "body", ":root"] {
		if sel.len() < root.len() || !sel[..root.len()].eq_ignore_ascii_case(root) {
			continue;
		}
		let rest = &sel[root.len()..];
		match rest.chars().next() {
			None => return Some(card_body.to_string()),
			Some(c) if c.is_ascii_alphanumeric() || c == '-' || c == '_' => continue,
			Some(c) if c.is_whitespace() || c == '>' || c == '+' || c == '~' => {
				return Some(format!("{card_body} {}", rest.trim_start()));
			},
			Some(_) => return Some(format!("{card_body}{rest}")),
		}
	}
	Some(format!("{scope} {sel}"))
}

// --- Shell assembly ---

fn escaped(text: &str) -> String {
	let mut out = String::with_capacity(text.len());
	for ch in text.chars() {
		match ch {
			'&' => out.push_str("&amp;"),
			'<' => out.push_str("&lt;"),
			'>' => out.push_str("&gt;"),
			'"' => out.push_str("&quot;"),
			'\'' => out.push_str("&#39;"),
			_ => out.push(ch),
		}
	}
	out
}

const SHELL_CSS: &str = r#"html { background: #15140f; }
body { margin: 0; background: #15140f; color: #efeeea; font-family: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; font-size: 14px; line-height: 1.5; -webkit-font-smoothing: antialiased; }
.ds-shell { display: grid; grid-template-columns: 13.5rem minmax(0, 1fr); align-items: start; min-height: 100vh; }
.ds-nav { position: sticky; top: 0; max-height: 100vh; overflow-y: auto; display: flex; flex-direction: column; gap: 1px; padding: 1rem 0.6rem 1.5rem; background: #1b1a18; border-right: 1px solid #2e2c29; }
.ds-nav-name { display: block; padding: 0.35rem 0.5rem 0.7rem; color: #efeeea; font-size: 0.95rem; font-weight: 600; text-decoration: none; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.ds-nav-group { margin: 0.9rem 0 0.25rem; padding: 0 0.5rem; color: #8e8b86; font-size: 0.68rem; font-weight: 600; letter-spacing: 0.06em; text-transform: uppercase; }
.ds-nav-item { display: block; padding: 0.32rem 0.5rem; border-radius: 0.4rem; color: #b9b5ad; font-size: 0.82rem; text-decoration: none; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.ds-nav-item:hover { background: rgba(255, 255, 255, 0.06); color: #efeeea; }
.ds-nav-item[aria-current="true"] { background: rgba(112, 52, 209, 0.24); color: #efeeea; }
.ds-nav-item:focus-visible { outline: 2px solid #b9a2f2; outline-offset: 2px; }
.ds-main { min-width: 0; display: flex; flex-direction: column; gap: 1.25rem; padding: 1.25rem 1.5rem 3rem; }
.ds-section { border: 1px solid #2e2c29; border-radius: 0.9rem; overflow: hidden; background: #1b1a18; scroll-margin-top: 1rem; }
.ds-section-head { display: flex; flex-direction: column; gap: 0.2rem; padding: 0.85rem 1.1rem; border-bottom: 1px solid #2e2c29; }
.ds-section-title { margin: 0; font-size: 0.95rem; font-weight: 600; }
.ds-section-summary { margin: 0; color: #a6a3b8; font-size: 0.8rem; }
.ds-card-body { position: relative; }
.ds-bar, .ds-scrim { display: none; }
@media (max-width: 760px) {
  .ds-shell { grid-template-columns: minmax(0, 1fr); }
  .ds-bar { display: flex; position: sticky; top: 0; z-index: 25; padding: 0.5rem 0.75rem; background: #15140f; }
  .ds-bar-toggle { display: inline-flex; align-items: center; gap: 0.5rem; max-width: 100%; padding: 0.4rem 0.65rem 0.4rem 0.45rem; border: 1px solid #2e2c29; border-radius: 0.6rem; background: #201f1d; color: #efeeea; font: inherit; font-size: 0.88rem; cursor: pointer; }
  .ds-bar-toggle:hover { background: #262422; }
  .ds-bar-toggle:focus-visible { outline: 2px solid #b9a2f2; outline-offset: 2px; }
  .ds-bar-count { display: inline-grid; place-items: center; min-width: 1.4rem; padding: 0.1rem 0.35rem; border-radius: 0.35rem; background: #2e2c29; color: #b9b5ad; font-size: 0.75rem; font-weight: 600; }
  .ds-bar-current { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
  .ds-bar-chevron { flex-shrink: 0; width: 1rem; height: 1rem; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; transition: transform 0.15s ease; }
  .ds-bar-toggle[aria-expanded="true"] .ds-bar-chevron { transform: rotate(180deg); }
  .ds-scrim:not([hidden]) { display: block; position: fixed; inset: 0; z-index: 15; background: rgba(0, 0, 0, 0.45); }
  .ds-nav { display: none; position: fixed; z-index: 20; top: 3.35rem; left: 0.6rem; width: max-content; max-width: calc(100vw - 1.2rem); max-height: 70vh; overflow-y: auto; border: 1px solid #2e2c29; border-radius: 0.75rem; background: #1b1a18; padding: 0.55rem 1.1rem 0.8rem 0.85rem; box-shadow: 0 18px 40px rgba(0, 0, 0, 0.5); }
  .ds-nav[data-open="true"] { display: flex; }
  .ds-nav-name { display: none; }
  .ds-nav-group, .ds-nav-item { flex-shrink: 0; }
  .ds-main { padding: 0.9rem; gap: 0.9rem; }
  .ds-section { scroll-margin-top: 4rem; }
}
@media (prefers-reduced-motion: reduce) {
  .ds-bar-chevron { transition: none; }
}
"#;

const SHELL_SCRIPT: &str = r#"(function () {
  var links = Array.prototype.slice.call(document.querySelectorAll('.ds-nav-item'));
  var toggle = document.querySelector('.ds-bar-toggle');
  var nav = document.getElementById('ds-nav');
  var scrim = document.querySelector('.ds-scrim');
  var current = document.querySelector('.ds-bar-current');

  function setOpen(open) {
    if (!toggle || !nav || !scrim) return;
    toggle.setAttribute('aria-expanded', open ? 'true' : 'false');
    if (open) {
      nav.setAttribute('data-open', 'true');
      scrim.hidden = false;
    } else {
      nav.removeAttribute('data-open');
      scrim.hidden = true;
    }
  }
  if (toggle) {
    toggle.addEventListener('click', function () {
      setOpen(toggle.getAttribute('aria-expanded') !== 'true');
    });
  }
  if (scrim) scrim.addEventListener('click', function () { setOpen(false); });
  document.addEventListener('keydown', function (event) {
    if (event.key === 'Escape') setOpen(false);
  });
  links.forEach(function (link) {
    link.addEventListener('click', function () { setOpen(false); });
  });

  if (!links.length || !('IntersectionObserver' in window)) return;
  var sections = {};
  links.forEach(function (link) {
    var id = (link.getAttribute('href') || '').slice(1);
    if (id) sections[id] = null;
  });
  var visible = {};
  function paint() {
    var active = null;
    links.forEach(function (link) {
      if (active) return;
      var id = (link.getAttribute('href') || '').slice(1);
      if (visible[id]) active = link;
    });
    links.forEach(function (link) {
      if (link === active) link.setAttribute('aria-current', 'true');
      else link.removeAttribute('aria-current');
    });
    if (active && current) current.textContent = active.textContent;
  }
  var observer = new IntersectionObserver(function (entries) {
    entries.forEach(function (entry) { visible[entry.target.id] = entry.isIntersecting; });
    paint();
  }, { rootMargin: '0px 0px -70% 0px' });
  Object.keys(sections).forEach(function (id) {
    var section = document.getElementById(id);
    if (section) observer.observe(section);
  });
})();"#;

/// Cards grouped by `group` (groups in first-appearance order, cards in
/// manifest order within a group) so the nav and the sections share one
/// order: walking the nav walks the page top to bottom.
fn group_cards(cards: &[StitchedCard]) -> Vec<&StitchedCard> {
	let mut groups: Vec<&str> = Vec::new();
	for card in cards {
		let group = card.group.as_str();
		if !groups.contains(&group) {
			groups.push(group);
		}
	}
	let mut grouped = Vec::with_capacity(cards.len());
	for group in groups {
		grouped.extend(cards.iter().filter(|card| card.group.as_str() == group));
	}
	grouped
}

/// Assembles the stitched document: stylesheet links and shell CSS in the
/// head, the nav and one section per card in the body, deduped scripts and
/// inline scripts at the end.
fn render_studio(name: &StudioName, cards: &[StitchedCard]) -> String {
	let cards = group_cards(cards);
	let title = escaped(name.as_str());
	let mut out = String::new();
	out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
	out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
	out.push_str(&format!("<title>{title}</title>\n"));

	let mut links: Vec<String> = Vec::new();
	let mut scripts: Vec<String> = Vec::new();
	for card in cards.iter().copied() {
		for link in &card.links {
			if !links.contains(link) {
				links.push(link.clone());
			}
		}
		for script in &card.scripts {
			if !scripts.contains(script) {
				scripts.push(script.clone());
			}
		}
	}
	for link in &links {
		out.push_str(&format!("<link rel=\"stylesheet\" href=\"{}\">\n", escaped(link)));
	}
	out.push_str("<style data-studio-shell>\n");
	out.push_str(SHELL_CSS);
	out.push_str("</style>\n");

	for (index, card) in cards.iter().enumerate() {
		let scope = format!("#ds-section-{index}");
		let card_body = format!("#ds-section-{index} .ds-card-body");
		for style in &card.styles {
			out.push_str(&format!("<style data-card=\"{index}\">\n"));
			out.push_str(&scope_css(style, &scope, &card_body));
			out.push_str("</style>\n");
		}
	}

	out.push_str("</head>\n<body>\n<header class=\"ds-bar\">\n");
	out.push_str("<button class=\"ds-bar-toggle\" type=\"button\" aria-expanded=\"false\" aria-controls=\"ds-nav\">\n");
	out.push_str(&format!("<span class=\"ds-bar-count\">{}</span>\n", cards.len()));
	let first_title = cards.first().map(|card| escaped(card.title.as_str())).unwrap_or_default();
	out.push_str(&format!("<span class=\"ds-bar-current\">{first_title}</span>\n"));
	out.push_str("<svg class=\"ds-bar-chevron\" viewBox=\"0 0 24 24\" aria-hidden=\"true\"><path d=\"M6 9l6 6 6-6\"/></svg>\n");
	out.push_str(
		"</button>\n</header>\n<div class=\"ds-scrim\" hidden></div>\n<div class=\"ds-shell\">\n",
	);
	out.push_str(&format!("<nav class=\"ds-nav\" id=\"ds-nav\" aria-label=\"{title}\">\n"));
	out.push_str(&format!("<a class=\"ds-nav-name\" href=\"#ds-top\">{title}</a>\n"));
	let mut current_group: Option<&str> = None;
	for (index, card) in cards.iter().enumerate() {
		let group = card.group.as_str();
		if current_group != Some(group) {
			current_group = Some(group);
			out.push_str(&format!("<span class=\"ds-nav-group\">{}</span>\n", escaped(group)));
		}
		out.push_str(&format!(
			"<a class=\"ds-nav-item\" href=\"#ds-section-{index}\">{}</a>\n",
			escaped(card.title.as_str())
		));
	}
	out.push_str("</nav>\n");

	out.push_str("<main class=\"ds-main\" id=\"ds-top\">\n");
	for (index, card) in cards.iter().enumerate() {
		out.push_str(&format!("<section class=\"ds-section\" id=\"ds-section-{index}\">\n"));
		out.push_str("<header class=\"ds-section-head\">\n");
		out.push_str(&format!(
			"<h2 class=\"ds-section-title\">{}</h2>\n",
			escaped(card.title.as_str())
		));
		if let Some(summary) = &card.summary {
			out.push_str(&format!(
				"<p class=\"ds-section-summary\">{}</p>\n",
				escaped(summary.as_str())
			));
		}
		out.push_str("</header>\n<div class=\"ds-card-body\">\n");
		out.push_str(&card.body);
		out.push_str("\n</div>\n</section>\n");
	}
	out.push_str("</main>\n</div>\n");

	for script in &scripts {
		out.push_str(&format!("<script src=\"{}\"></script>\n", escaped(script)));
	}
	for card in cards {
		for inline in &card.inline_scripts {
			out.push_str("<script>\n");
			out.push_str(inline);
			out.push_str("\n</script>\n");
		}
	}
	out.push_str("<script>\n");
	out.push_str(SHELL_SCRIPT);
	out.push_str("\n</script>\n</body>\n</html>\n");
	out
}

#[cfg(test)]
#[path = "studio.test.rs"]
mod test;
