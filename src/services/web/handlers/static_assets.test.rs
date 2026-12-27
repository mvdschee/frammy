use super::{decode_request_path, open, serve};
use crate::{
	core::{
		handlers::filesystem::ConfinedDir,
		models::{
			config::{AssetsDir, DataDir},
			filesystem::{RelativePath, SafePath},
		},
	},
	utils::{TestDir, write_test_file},
};
use axum::{
	body::to_bytes,
	http::{Method, StatusCode, Uri, header},
};
use std::os::unix::fs::symlink;

fn site(dir: &TestDir) -> ConfinedDir {
	ConfinedDir::open_trusted(&SafePath::new(dir.path_str().as_ref()).unwrap()).unwrap()
}

fn write(root: &TestDir, relative: &str, bytes: &[u8]) {
	write_test_file(root.path_str().as_ref(), relative, bytes).unwrap();
}

async fn call(
	assets: &ConfinedDir,
	method: Method,
	path: &str,
) -> (StatusCode, Option<String>, Vec<u8>) {
	let uri: Uri = path.parse().unwrap();
	let response = serve(assets, method, uri).await;
	let status = response.status();
	let content_type = response
		.headers()
		.get(header::CONTENT_TYPE)
		.and_then(|value| value.to_str().ok())
		.map(str::to_owned);
	let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap().to_vec();
	(status, content_type, body)
}

#[tokio::test]
async fn serves_assets_spa_fallback_and_head_without_directory_listings() {
	let dir = TestDir::named("static-assets-serve").unwrap();
	write(&dir, "index.html", b"<h1>index</h1>");
	write(&dir, "assets/app.css", b"body{}");
	write(&dir, "assets/app.js", b"console.log(1)");
	let assets = site(&dir);

	let (status, content_type, body) = call(&assets, Method::GET, "/").await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(content_type.as_deref(), Some("text/html; charset=utf-8"));
	assert_eq!(body, b"<h1>index</h1>");

	let (status, content_type, body) = call(&assets, Method::GET, "/assets/app.css").await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(content_type.as_deref(), Some("text/css; charset=utf-8"));
	assert_eq!(body, b"body{}");

	let (status, content_type, body) = call(&assets, Method::GET, "/assets/app.js").await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(content_type.as_deref(), Some("text/javascript; charset=utf-8"));
	assert_eq!(body, b"console.log(1)");

	// unknown client routes and directory paths fall back to the root index
	for path in ["/settings/profile", "/assets", "/assets/"] {
		let (status, _, body) = call(&assets, Method::GET, path).await;
		assert_eq!(status, StatusCode::OK, "{path}");
		assert_eq!(body, b"<h1>index</h1>", "{path}");
	}

	// HEAD keeps the headers but sends no body
	let (status, content_type, body) = call(&assets, Method::HEAD, "/index.html").await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(content_type.as_deref(), Some("text/html; charset=utf-8"));
	assert!(body.is_empty());

	// non-GET/HEAD is not served
	let (status, _, _) = call(&assets, Method::POST, "/index.html").await;
	assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn missing_index_yields_404_and_never_a_directory_listing() {
	let dir = TestDir::named("static-assets-no-index").unwrap();
	write(&dir, "assets/secret-name.txt", b"content");
	let assets = site(&dir);

	for path in ["/", "/assets", "/assets/", "/missing"] {
		let (status, _, body) = call(&assets, Method::GET, path).await;
		assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
		assert!(!String::from_utf8_lossy(&body).contains("secret-name"), "{path}");
	}
}

#[tokio::test]
async fn symlinks_sibling_prefixes_and_traversal_never_leak_outside_files() -> crate::Result<()> {
	let dir = TestDir::named("static-assets-symlinks")?;
	let outside = TestDir::named("static-assets-outside")?;
	std::fs::write(outside.path().join("secret.txt"), b"TOP SECRET")?;
	write(&dir, "index.html", b"safe-index");

	symlink(outside.path().join("secret.txt"), dir.path().join("link.txt"))?;
	symlink(outside.path(), dir.path().join("link-dir"))?;

	// a sibling directory with a shared string prefix, outside the asset root
	let sibling = dir
		.path()
		.with_file_name(format!("{}-sibling", dir.path().file_name().unwrap().to_string_lossy()));
	std::fs::create_dir_all(&sibling)?;
	std::fs::write(sibling.join("secret.txt"), b"TOP SECRET")?;

	let assets = site(&dir);
	for path in [
		"/link.txt",
		"/link-dir/secret.txt",
		"/../secret.txt",
		"/%2e%2e/secret.txt",
		"/%2e%2e%2fsecret.txt",
		"/assets/../../secret.txt",
		"/dist-secret/secret.txt",
	] {
		let (status, _, body) = call(&assets, Method::GET, path).await;
		assert!(status == StatusCode::OK || status == StatusCode::NOT_FOUND, "{path}: {status}");
		if status == StatusCode::OK {
			assert_eq!(body, b"safe-index", "{path}");
		}
		assert!(!String::from_utf8_lossy(&body).contains("TOP SECRET"), "{path}");
	}

	let _ = std::fs::remove_dir_all(&sibling);
	Ok(())
}

#[test]
fn decode_rejects_malformed_traversal_nul_and_backslash_paths() {
	assert_eq!(decode_request_path("/").unwrap().as_str(), "");
	assert_eq!(decode_request_path("/settings/").unwrap().as_str(), "");
	assert_eq!(decode_request_path("/assets/app.css").unwrap().as_str(), "assets/app.css");
	assert_eq!(decode_request_path("/a/../b").unwrap().as_str(), "b");
	assert!(decode_request_path("/%2e%2e/secret").is_none());
	assert!(decode_request_path("/%zz").is_none());
	assert!(decode_request_path("/a%00b").is_none());
	assert!(decode_request_path("/a\\b").is_none());
	assert_eq!(RelativePath::try_new("assets/app.css").unwrap().as_str(), "assets/app.css");
}

#[test]
fn open_requires_disjoint_data_and_asset_roots() -> crate::Result<()> {
	let root = TestDir::named("static-assets-disjoint")?;
	let data_path = root.child("data")?;
	let assets_path = root.child("assets")?;
	let data = DataDir::try_new(data_path.to_str().unwrap())?;
	let assets = AssetsDir::try_new(assets_path.to_str().unwrap())?;
	assert!(open(&data, &assets)?.is_some());

	// a missing asset directory leaves the server API-only
	let missing = AssetsDir::try_new(root.path().join("missing").to_str().unwrap())?;
	assert!(open(&data, &missing)?.is_none());

	// assets inside data, data inside assets, and equal roots are rejected
	let nested_assets_path = data_path.join("assets");
	std::fs::create_dir_all(&nested_assets_path)?;
	let nested_assets = AssetsDir::try_new(nested_assets_path.to_str().unwrap())?;
	assert!(open(&data, &nested_assets).is_err());

	let nested_data_path = assets_path.join("data");
	std::fs::create_dir_all(&nested_data_path)?;
	let nested_data = DataDir::try_new(nested_data_path.to_str().unwrap())?;
	assert!(open(&nested_data, &assets).is_err());

	let same = DataDir::try_new(assets_path.to_str().unwrap())?;
	assert!(open(&same, &assets).is_err());

	// a symlinked asset root that resolves to the data root is rejected too
	let linked_path = root.path().join("assets-link");
	symlink(&data_path, &linked_path)?;
	let linked = AssetsDir::try_new(linked_path.to_str().unwrap())?;
	assert!(open(&data, &linked).is_err());
	Ok(())
}

#[test]
fn static_handling_does_not_expose_the_data_root() -> crate::Result<()> {
	// the overlap check is what keeps `.data`/keys/db out of the static tree
	let root = TestDir::named("static-assets-data-escape")?;
	let data_path = root.child("data")?;
	std::fs::write(data_path.join("store.db"), b"db")?;
	let data = DataDir::try_new(data_path.to_str().unwrap())?;
	let assets = AssetsDir::try_new(root.path().to_str().unwrap())?;
	assert!(open(&data, &assets).is_err());
	Ok(())
}
