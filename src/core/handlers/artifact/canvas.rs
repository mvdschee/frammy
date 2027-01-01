//! Design canvas document: a design artifact's optional `canvas.json` gives
//! the studio its artboards (page file, position, size, title) and text
//! annotations. The preview route serves the parsed document at the reserved
//! `__canvas.json` path, so the studio's canvas view lays the artboards out
//! and frames each page; a design without a usable canvas reads as not found
//! and the studio falls back to its single `index.html` iframe.

use super::artifacts::{PreviewFile, artifact_dir, bounded_trimmed, load_owned_artifact};
use crate::{
	Error, Result,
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
use serde::{Serialize, Serializer};
use serde_json::Value;

/// Reserved preview path that serves the parsed canvas document. Never a real
/// artifact file: the preview route intercepts it before file lookup.
pub const CANVAS_DOCUMENT_PATH: &str = "__canvas.json";

/// The canvas file in the artifact folder.
const CANVAS_FILE: &str = "canvas.json";
/// Largest `canvas.json` read.
const CANVAS_MAX_BYTES: u64 = 256 * 1024;
/// Artboards the studio canvas renders; entries past this are ignored.
const MAX_ARTBOARDS: usize = 32;
/// Text annotations rendered on the canvas; entries past this are ignored.
const MAX_ANNOTATIONS: usize = 64;
/// Character caps for canvas text fields.
const MAX_TITLE_CHARS: usize = 120;
const MAX_TEXT_CHARS: usize = 2000;
const MAX_KIND_CHARS: usize = 40;
/// Artboard coordinates are clamped to this many pixels from the origin.
const COORD_LIMIT: i64 = 100_000;
/// Largest artboard edge in CSS pixels.
const SIZE_MAX: u32 = 10_000;
/// An artboard without a `w`/`h` and no `$preview` size takes these.
const DEFAULT_ARTBOARD_WIDTH: u32 = 1280;
const DEFAULT_ARTBOARD_HEIGHT: u32 = 800;

newtype!(
	/// One artboard's page: a validated path relative to the artifact root.
	CanvasFile(RelativePath)
);

impl CanvasFile {
	fn try_new(raw: &str) -> Option<Self> {
		let trimmed = raw.trim().trim_start_matches("./");
		let relative = filesystem::validate_relative(trimmed).ok()?;
		if relative.as_str().is_empty() {
			return None;
		}
		Some(Self(relative))
	}
}

impl Serialize for CanvasFile {
	fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
		serializer.serialize_str(self.0.as_str())
	}
}

newtype!(
	/// One artboard title: trimmed, non-empty, bounded.
	CanvasTitle(String),
	derive(Serialize)
);

impl CanvasTitle {
	fn try_new(raw: &str) -> Option<Self> {
		bounded_trimmed(raw, MAX_TITLE_CHARS).map(Self)
	}
}

newtype!(
	/// One annotation's text: trimmed, non-empty, bounded.
	CanvasText(String),
	derive(Serialize)
);

impl CanvasText {
	fn try_new(raw: &str) -> Option<Self> {
		bounded_trimmed(raw, MAX_TEXT_CHARS).map(Self)
	}
}

newtype!(
	/// An annotation's style name (`title1`, ...); unknown kinds pass through
	/// and render as plain notes.
	CanvasAnnotationKind(String),
	derive(Serialize)
);

impl CanvasAnnotationKind {
	fn try_new(raw: &str) -> Option<Self> {
		bounded_trimmed(raw, MAX_KIND_CHARS).map(Self)
	}
}

newtype!(
	/// An artboard/annotation coordinate in CSS pixels, clamped.
	CanvasCoord(i64),
	derive(Serialize, Copy)
);

impl CanvasCoord {
	fn clamped(value: i64) -> Self {
		Self(value.clamp(-COORD_LIMIT, COORD_LIMIT))
	}
}

newtype!(
	/// An artboard edge or annotation width in CSS pixels.
	CanvasSize(u32),
	derive(Serialize, Copy)
);

/// One artboard on the studio canvas.
#[derive(Serialize)]
pub(super) struct CanvasArtboard {
	file: CanvasFile,
	title: CanvasTitle,
	x: CanvasCoord,
	y: CanvasCoord,
	w: CanvasSize,
	h: CanvasSize,
}

/// One text annotation on the canvas; `maxW` is the design export's name.
#[derive(Serialize)]
pub(super) struct CanvasAnnotation {
	x: CanvasCoord,
	y: CanvasCoord,
	#[serde(skip_serializing_if = "Option::is_none")]
	w: Option<CanvasSize>,
	#[serde(rename = "maxW", skip_serializing_if = "Option::is_none")]
	max_w: Option<CanvasSize>,
	text: CanvasText,
	#[serde(skip_serializing_if = "Option::is_none")]
	kind: Option<CanvasAnnotationKind>,
}

/// The canvas document served at `__canvas.json`.
#[derive(Serialize)]
pub(super) struct CanvasDocument {
	artboards: Vec<CanvasArtboard>,
	annotations: Vec<CanvasAnnotation>,
}

/// Parses `canvas.json` tolerantly: entries without a usable file are
/// skipped, unknown fields are ignored, numbers are clamped. `None` when the
/// input is not an object with at least one usable artboard.
pub(super) fn parse_canvas(raw: &str) -> Option<CanvasDocument> {
	let value: Value = serde_json::from_str(raw).ok()?;
	let object = value.as_object()?;
	let entries = object.get("artboards")?.as_array()?;
	let (default_w, default_h) = preview_size(object);

	let mut artboards = Vec::new();
	for entry in entries {
		if artboards.len() >= MAX_ARTBOARDS {
			break;
		}
		let Some(record) = entry.as_object() else {
			continue;
		};
		let Some(file) = record.get("file").and_then(Value::as_str).and_then(CanvasFile::try_new)
		else {
			continue;
		};
		let x = coord_of(record.get("x"));
		let y = coord_of(record.get("y"));
		let w = size_of(record.get("w")).unwrap_or(default_w);
		let h = size_of(record.get("h")).unwrap_or(default_h);
		let title = record
			.get("title")
			.and_then(Value::as_str)
			.and_then(CanvasTitle::try_new)
			.unwrap_or_else(|| title_from_file(&file));
		artboards.push(CanvasArtboard {
			file,
			title,
			x,
			y,
			w,
			h,
		});
	}
	if artboards.is_empty() {
		return None;
	}

	let mut annotations = Vec::new();
	if let Some(entries) = object.get("annotations").and_then(Value::as_array) {
		for entry in entries {
			if annotations.len() >= MAX_ANNOTATIONS {
				break;
			}
			let Some(record) = entry.as_object() else {
				continue;
			};
			let Some(text) =
				record.get("text").and_then(Value::as_str).and_then(CanvasText::try_new)
			else {
				continue;
			};
			annotations.push(CanvasAnnotation {
				x: coord_of(record.get("x")),
				y: coord_of(record.get("y")),
				w: size_of(record.get("w")),
				max_w: size_of(record.get("maxW")),
				text,
				kind: record
					.get("kind")
					.and_then(Value::as_str)
					.and_then(CanvasAnnotationKind::try_new),
			});
		}
	}

	Some(CanvasDocument {
		artboards,
		annotations,
	})
}

/// The design export's `$preview` size, used as the default artboard size
/// when an artboard leaves `w` or `h` out.
fn preview_size(object: &serde_json::Map<String, Value>) -> (CanvasSize, CanvasSize) {
	let preview = object.get("$preview").and_then(Value::as_object);
	let w = preview
		.and_then(|size| size_of(size.get("w")))
		.unwrap_or(CanvasSize(DEFAULT_ARTBOARD_WIDTH));
	let h = preview
		.and_then(|size| size_of(size.get("h")))
		.unwrap_or(CanvasSize(DEFAULT_ARTBOARD_HEIGHT));
	(w, h)
}

/// A coordinate from its JSON value: rounded and clamped; missing or invalid
/// reads as the origin.
fn coord_of(value: Option<&Value>) -> CanvasCoord {
	let Some(number) = value.and_then(Value::as_f64).filter(|n| n.is_finite()) else {
		return CanvasCoord::clamped(0);
	};
	CanvasCoord::clamped(number.round() as i64)
}

/// A positive size from its JSON value: rounded and clamped; missing,
/// non-numeric or non-positive reads as `None`.
fn size_of(value: Option<&Value>) -> Option<CanvasSize> {
	let number = value?.as_f64()?;
	if !number.is_finite() || number < 1.0 {
		return None;
	}
	let rounded = number.round().clamp(1.0, SIZE_MAX as f64) as u32;
	Some(CanvasSize(rounded))
}

/// An artboard without a title takes its file's stem, or "Artboard".
fn title_from_file(file: &CanvasFile) -> CanvasTitle {
	let name = file.file_name().unwrap_or("Artboard");
	let stem = name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(name);
	CanvasTitle::try_new(stem).unwrap_or_else(|| CanvasTitle("Artboard".to_string()))
}

/// Canvas document for the preview route: `__canvas.json`. Ownership first
/// (another user's or a soft-deleted artifact reads as not found), then the
/// artifact's `canvas.json`; a missing or unusable file, or no artboard
/// naming an existing regular file, reads as not found so the studio falls
/// back to its single `index.html` view.
pub fn load_canvas_document(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<PreviewFile> {
	let not_found = || Error::NotFound("canvas not found".to_string());

	let artifact = load_owned_artifact(db, user_id, artifact_id)?;
	let folder = artifact_dir(data_dir, artifact.user_id, artifact.id)?;
	let canvas_path = filesystem::validate_relative(CANVAS_FILE)?;
	let raw = filesystem::read_utf8_under(folder.as_ref(), &canvas_path, CANVAS_MAX_BYTES)
		.map_err(|_| not_found())?;
	let mut document = parse_canvas(&raw).ok_or_else(not_found)?;

	document.artboards.retain(|artboard| {
		filesystem::regular_metadata_under(folder.as_ref(), &artboard.file).is_ok()
	});
	if document.artboards.is_empty() {
		return Err(not_found());
	}

	let bytes = serde_json::to_vec(&document)
		.map_err(|e| Error::Artifact(format!("canvas could not be encoded: {e}")))?;
	Ok(PreviewFile {
		bytes,
		media_type: PreviewMediaType::Json,
	})
}

#[cfg(test)]
#[path = "canvas.test.rs"]
mod test;
