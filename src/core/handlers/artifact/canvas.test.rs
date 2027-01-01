use super::{load_canvas_document, parse_canvas};
use crate::{
	Error, Result,
	core::{
		handlers::artifact::artifacts::{artifact_dir, create_artifact},
		models::{
			artifact::artifacts::{
				ArtifactId, ArtifactKind, ArtifactTitle, CreateArtifactPayload, PreviewMediaType,
			},
			auth::UserId,
			config::{DataDir, StorageLimits},
			filesystem::SafePath,
		},
	},
	repository::db::Database,
	utils::{TestDir, seed_user, write_test_file},
};
use serde_json::Value;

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

fn create_design(
	db: &Database,
	data_dir: &DataDir,
	user: UserId,
	title: &str,
) -> Result<(ArtifactId, String)> {
	let artifact = create_artifact(
		db,
		data_dir,
		&StorageLimits::defaults(),
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new(title)?,
			kind: ArtifactKind::Design,
		},
	)?;
	let folder = artifact_dir(data_dir, user, artifact.id)?;
	let path = folder.as_ref().as_str().to_string();
	Ok((artifact.id, path))
}

#[test]
fn parses_artboards_and_annotations_with_fallbacks() {
	let raw = serde_json::json!({
		"artboards": [
			{ "file": "./Main.html", "x": 0, "y": -12, "w": 1440, "h": 1260, "title": "Office playlist", "expand": "fill", "is_interactive": true },
			{ "file": "pages/second.html", "x": 1520 },
			{ "file": "pages/untitled.html", "w": -5, "h": 0, "title": "  " },
			{ "file": "" },
			{ "file": "../escape.html", "w": 100, "h": 100 },
			"not an object"
		],
		"annotations": [
			{ "id": "directions", "x": 1520, "y": -300, "w": 240, "maxW": 4480, "text": "  Directions  ", "kind": "title1" },
			{ "x": 10, "y": 20, "text": "" },
			{ "x": 5 }
		],
		"launch": { "view": "canvas" },
		"$preview": { "w": 390, "h": 844 }
	})
	.to_string();
	let document = parse_canvas(&raw).expect("canvas parses");
	let value = serde_json::to_value(&document).expect("document serializes");

	let artboards = value["artboards"].as_array().expect("artboards array");
	assert_eq!(artboards.len(), 3);
	assert_eq!(artboards[0]["file"], "Main.html");
	assert_eq!(artboards[0]["title"], "Office playlist");
	assert_eq!(artboards[0]["x"], 0);
	assert_eq!(artboards[0]["y"], -12);
	assert_eq!(artboards[0]["w"], 1440);
	assert_eq!(artboards[0]["h"], 1260);

	// missing x/y reads as the origin, missing w/h takes the $preview size,
	// and a missing/blank title falls back to the file stem
	assert_eq!(artboards[1]["file"], "pages/second.html");
	assert_eq!(artboards[1]["title"], "second");
	assert_eq!(artboards[1]["x"], 1520);
	assert_eq!(artboards[1]["y"], 0);
	assert_eq!(artboards[1]["w"], 390);
	assert_eq!(artboards[1]["h"], 844);
	assert_eq!(artboards[2]["title"], "untitled");
	assert_eq!(artboards[2]["w"], 390);
	assert_eq!(artboards[2]["h"], 844);

	let annotations = value["annotations"].as_array().expect("annotations array");
	assert_eq!(annotations.len(), 1);
	assert_eq!(annotations[0]["text"], "Directions");
	assert_eq!(annotations[0]["x"], 1520);
	assert_eq!(annotations[0]["y"], -300);
	assert_eq!(annotations[0]["w"], 240);
	assert_eq!(annotations[0]["maxW"], 4480);
	assert_eq!(annotations[0]["kind"], "title1");
	assert!(annotations[0].get("id").is_none());
}

#[test]
fn clamps_coordinates_and_caps_entries_and_text() {
	let artboards: Vec<Value> = (0..40)
		.map(|index| {
			serde_json::json!({
				"file": format!("p{index}.html"),
				"x": 999999,
				"y": -999999,
				"w": 999999,
				"h": 0.2,
				"title": "t".repeat(200)
			})
		})
		.collect();
	let annotations: Vec<Value> = (0..80)
		.map(|_| {
			serde_json::json!({
				"x": 1,
				"y": 2,
				"text": "t".repeat(3000),
				"kind": "k".repeat(80)
			})
		})
		.collect();
	let raw = serde_json::json!({ "artboards": artboards, "annotations": annotations }).to_string();
	let document = parse_canvas(&raw).expect("canvas parses");
	let value = serde_json::to_value(&document).expect("document serializes");

	let artboards = value["artboards"].as_array().expect("artboards array");
	assert_eq!(artboards.len(), 32);
	assert_eq!(artboards[0]["x"], 100_000);
	assert_eq!(artboards[0]["y"], -100_000);
	assert_eq!(artboards[0]["w"], 10_000);
	// a sub-pixel height is unusable and takes the default size
	assert_eq!(artboards[0]["h"], 800);
	assert_eq!(artboards[0]["title"].as_str().expect("title").chars().count(), 120);

	let annotations = value["annotations"].as_array().expect("annotations array");
	assert_eq!(annotations.len(), 64);
	assert_eq!(annotations[0]["text"].as_str().expect("text").chars().count(), 2000);
	assert_eq!(annotations[0]["kind"].as_str().expect("kind").chars().count(), 40);
}

#[test]
fn rejects_unusable_canvas_files() {
	assert!(parse_canvas("not json").is_none());
	assert!(parse_canvas("{}").is_none());
	assert!(parse_canvas(r#"{"artboards":[]}"#).is_none());
	assert!(parse_canvas(r#"{"artboards":"nope"}"#).is_none());
	assert!(parse_canvas(r#"{"artboards":[{"file":"../escape.html"}]}"#).is_none());
	assert!(parse_canvas(r#"{"artboards":[{"file":"   "}]}"#).is_none());
	assert!(parse_canvas(r#"{"artboards":[{"w":100,"h":100}]}"#).is_none());
}

#[test]
fn loads_only_existing_artboards() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-canvas-test-load")?;
	let user = seed_user(&db, UserId::new());
	let (artifact_id, folder) = create_design(&db, &data_dir, user, "Landing")?;
	write_test_file(&folder, "pages/home.html", b"<!doctype html><h1>home</h1>")?;
	write_test_file(
		&folder,
		"canvas.json",
		serde_json::json!({
			"artboards": [
				{ "file": "pages/home.html", "title": "Home", "x": 0, "y": 0, "w": 1200, "h": 900 },
				{ "file": "missing.html" },
				{ "file": "../escape.html" }
			],
			"annotations": [{ "x": 1, "y": 2, "text": "Note" }]
		})
		.to_string()
		.as_bytes(),
	)?;

	let file = load_canvas_document(&db, &data_dir, user, artifact_id)?;
	assert_eq!(file.media_type, PreviewMediaType::Json);
	let value: Value = serde_json::from_slice(&file.bytes)
		.map_err(|e| Error::Config(crate::utils::json_error_location(&e)))?;
	let artboards = value["artboards"].as_array().expect("artboards array");
	assert_eq!(artboards.len(), 1);
	assert_eq!(artboards[0]["file"], "pages/home.html");
	assert_eq!(artboards[0]["title"], "Home");
	assert_eq!(artboards[0]["w"], 1200);
	let annotations = value["annotations"].as_array().expect("annotations array");
	assert_eq!(annotations.len(), 1);
	assert_eq!(annotations[0]["text"], "Note");
	Ok(())
}

#[test]
fn missing_or_unusable_canvas_is_not_found() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-canvas-test-notfound")?;
	let user = seed_user(&db, UserId::new());
	let (artifact_id, folder) = create_design(&db, &data_dir, user, "Landing")?;
	write_test_file(&folder, "index.html", b"<h1>home</h1>")?;

	// no canvas.json: a plain design
	assert!(matches!(
		load_canvas_document(&db, &data_dir, user, artifact_id),
		Err(Error::NotFound(_))
	));

	// a canvas.json whose artboards all point at missing files reads the same
	write_test_file(&folder, "canvas.json", br#"{"artboards":[{"file":"missing.html"}]}"#)?;
	assert!(matches!(
		load_canvas_document(&db, &data_dir, user, artifact_id),
		Err(Error::NotFound(_))
	));

	// another user's id is not found even with a usable canvas
	write_test_file(&folder, "home.html", b"<h1>home</h1>")?;
	write_test_file(&folder, "canvas.json", br#"{"artboards":[{"file":"home.html"}]}"#)?;
	let other = seed_user(&db, UserId::new());
	assert!(matches!(
		load_canvas_document(&db, &data_dir, other, artifact_id),
		Err(Error::NotFound(_))
	));
	Ok(())
}
