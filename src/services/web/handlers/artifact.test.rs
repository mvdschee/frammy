use super::THUMBNAIL_CACHE_CONTROL;
use crate::{
	core::{
		handlers::{
			artifact::artifacts::{artifact_dir, create_artifact, delete_artifact},
			filesystem as fs_handlers,
		},
		models::{
			artifact::artifacts::{ArtifactId, ArtifactKind, ArtifactTitle, CreateArtifactPayload},
			auth::UserId,
		},
	},
	services::web::{
		HttpServerState,
		middleware::security_headers,
		routes,
		tests::{TEST_ORIGIN, TEST_SETUP_TOKEN, test_state},
	},
	utils::{TestDir, seed_user, write_test_file},
};
use axum::{
	Router,
	body::{Body, to_bytes},
	extract::ConnectInfo,
	http::{HeaderMap, Request, StatusCode},
	middleware as axum_middleware,
};
use serde_json::Value;
use std::net::SocketAddr;
use tower::ServiceExt;

const APP_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'";
const PREVIEW_CSP: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; img-src 'self' data: blob:; font-src 'self' data: blob: https://fonts.gstatic.com; media-src 'self' data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'; sandbox allow-scripts allow-forms allow-popups";

fn app(state: &HttpServerState) -> Router {
	routes::router(state)
		.unwrap()
		.layer(axum_middleware::from_fn_with_state(state.clone(), security_headers))
		.with_state(state.clone())
}

fn connect_info() -> ConnectInfo<SocketAddr> {
	ConnectInfo("10.0.0.1:50000".parse::<SocketAddr>().unwrap())
}

async fn call(app: &Router, req: Request<Body>) -> crate::Result<(StatusCode, HeaderMap, Vec<u8>)> {
	let res = app.clone().oneshot(req).await.map_err(|e| crate::Error::Config(e.to_string()))?;
	let status = res.status();
	let headers = res.headers().clone();
	let body = to_bytes(res.into_body(), 64 * 1024)
		.await
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	Ok((status, headers, body.to_vec()))
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
	headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned)
}

fn get_request(uri: &str, cookie: Option<&str>) -> crate::Result<Request<Body>> {
	let mut builder = Request::builder().method("GET").uri(uri).extension(connect_info());
	if let Some(cookie) = cookie {
		builder = builder.header("cookie", cookie);
	}
	builder.body(Body::empty()).map_err(|e| crate::Error::Config(e.to_string()))
}

async fn login(app: &Router) -> crate::Result<String> {
	let addr =
		"10.0.0.1:50000".parse::<SocketAddr>().map_err(|e| crate::Error::Config(e.to_string()))?;
	let req = Request::builder()
		.method("POST")
		.uri("/api/v1/auth/login")
		.header("origin", TEST_ORIGIN)
		.header("content-type", "application/json")
		.extension(ConnectInfo(addr))
		.body(Body::from(format!(
			r#"{{"email":"owner@example.com","password":"hunter2hunter2","setup_token":"{TEST_SETUP_TOKEN}"}}"#
		)))
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, headers, _) = call(app, req).await?;
	assert_eq!(status, StatusCode::OK);

	headers
		.get_all("set-cookie")
		.iter()
		.filter_map(|v| v.to_str().ok())
		.find(|v| v.starts_with("jwt_token="))
		.and_then(|v| v.split(';').next())
		.map(str::to_owned)
		.ok_or_else(|| crate::Error::Config("login did not set a jwt_token cookie".to_string()))
}

fn design_payload(title: &str) -> crate::Result<CreateArtifactPayload> {
	Ok(CreateArtifactPayload {
		title: ArtifactTitle::try_new(title)?,
		kind: ArtifactKind::Design,
	})
}

struct Fixture {
	state: HttpServerState,
	app: Router,
	_dir: TestDir,
	cookie: String,
	preview_token: String,
	artifact_id: ArtifactId,
	user_id: UserId,
	folder: String,
}

impl Fixture {
	fn write(&self, path: &str, bytes: &[u8]) -> crate::Result<()> {
		write_test_file(&self.folder, path, bytes)?;
		Ok(())
	}

	fn preview_request(&self, path_and_query: &str) -> crate::Result<Request<Body>> {
		let uri = format!(
			"/api/v1/artifacts/{}/preview/{}/{path_and_query}",
			self.artifact_id, self.preview_token
		);
		get_request(&uri, None)
	}

	fn preview_request_with(
		&self,
		artifact_id: ArtifactId,
		token: &str,
		path: &str,
	) -> crate::Result<Request<Body>> {
		get_request(&format!("/api/v1/artifacts/{artifact_id}/preview/{token}/{path}"), None)
	}
}

async fn mint_preview_token(
	app: &Router,
	cookie: &str,
	artifact_id: ArtifactId,
) -> crate::Result<String> {
	let req = Request::builder()
		.method("POST")
		.uri(format!("/api/v1/artifacts/{artifact_id}/preview-token"))
		.header("origin", TEST_ORIGIN)
		.header("cookie", cookie)
		.extension(connect_info())
		.body(Body::empty())
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, headers, body) = call(app, req).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "set-cookie"), None);
	let json: Value = serde_json::from_slice(&body).map_err(|e| {
		crate::Error::Config(format!(
			"bad preview-token response: {}",
			crate::utils::json_error_location(&e)
		))
	})?;
	json["token"]
		.as_str()
		.map(str::to_owned)
		.ok_or_else(|| crate::Error::Config("preview-token response has no token".to_string()))
}

async fn fixture() -> crate::Result<Fixture> {
	let (state, dir) = test_state(false);
	let app = app(&state);
	let cookie = login(&app).await?;

	let req = Request::builder()
		.method("POST")
		.uri("/api/v1/artifacts")
		.header("origin", TEST_ORIGIN)
		.header("cookie", &cookie)
		.header("content-type", "application/json")
		.extension(connect_info())
		.body(Body::from(r#"{"title":"Landing page","kind":"design"}"#))
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, _, body) = call(&app, req).await?;
	assert_eq!(status, StatusCode::CREATED);
	let json: Value = serde_json::from_slice(&body).map_err(|e| {
		crate::Error::Config(format!(
			"bad artifact response: {}",
			crate::utils::json_error_location(&e)
		))
	})?;
	let id = json["id"]
		.as_str()
		.ok_or_else(|| crate::Error::Config("artifact response has no id".to_string()))?;
	let artifact_id = ArtifactId::parse(id).map_err(|e| crate::Error::Config(e.to_string()))?;
	let user_id = json["user_id"]
		.as_str()
		.ok_or_else(|| crate::Error::Config("artifact response has no user_id".to_string()))?;
	let user_id = UserId::parse(user_id).map_err(|e| crate::Error::Config(e.to_string()))?;
	let folder = artifact_dir(&state.data_dir, user_id, artifact_id)?;
	let folder = folder.as_ref().as_str().to_string();
	let preview_token = mint_preview_token(&app, &cookie, artifact_id).await?;

	Ok(Fixture {
		state,
		app,
		_dir: dir,
		cookie,
		preview_token,
		artifact_id,
		user_id,
		folder,
	})
}

#[tokio::test]
async fn preview_serves_index_for_empty_path_and_ignores_query() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("index.html", b"<!doctype html><h1>studio</h1>")?;

	for path in ["", "?t=123", "index.html?t=456"] {
		let (status, headers, body) = call(&fx.app, fx.preview_request(path)?).await?;
		assert_eq!(status, StatusCode::OK, "path {path:?}");
		assert_eq!(body, b"<!doctype html><h1>studio</h1>", "path {path:?}");
		assert_eq!(header(&headers, "content-type").as_deref(), Some("text/html"), "path {path:?}");
		assert_eq!(header(&headers, "cache-control").as_deref(), Some("no-store"), "path {path:?}");
	}

	// `/preview/{token}` without the trailing slash is the same empty path
	for query in ["", "?t=789"] {
		let uri =
			format!("/api/v1/artifacts/{}/preview/{}{query}", fx.artifact_id, fx.preview_token);
		let (status, headers, body) = call(&fx.app, get_request(&uri, None)?).await?;
		assert_eq!(status, StatusCode::OK, "query {query:?}");
		assert_eq!(body, b"<!doctype html><h1>studio</h1>", "query {query:?}");
		assert_eq!(header(&headers, "content-type").as_deref(), Some("text/html"));
		assert_eq!(header(&headers, "cache-control").as_deref(), Some("no-store"));
	}
	Ok(())
}

#[tokio::test]
async fn preview_content_types_match_extension() -> crate::Result<()> {
	let fx = fixture().await?;
	let cases = [
		("index.html", "text/html"),
		("style.css", "text/css"),
		("app.js", "text/javascript"),
		("mod.mjs", "text/javascript"),
		("data.json", "application/json"),
		("icon.svg", "image/svg+xml"),
		("pix.png", "image/png"),
		("pix.jpg", "image/jpeg"),
		("pix.jpeg", "image/jpeg"),
		("pix.webp", "image/webp"),
		("pix.gif", "image/gif"),
		("font.woff", "font/woff"),
		("font.woff2", "font/woff2"),
		("font.ttf", "font/ttf"),
		("clip.mp3", "audio/mpeg"),
		("movie.mp4", "video/mp4"),
		("movie.webm", "video/webm"),
		("blob.bin", "application/octet-stream"),
	];

	for (path, expected) in cases {
		fx.write(path, b"x")?;
		let (status, headers, _) = call(&fx.app, fx.preview_request(path)?).await?;
		assert_eq!(status, StatusCode::OK, "{path}");
		assert_eq!(header(&headers, "content-type").as_deref(), Some(expected), "{path}");
		assert_eq!(header(&headers, "cache-control").as_deref(), Some("no-store"), "{path}");
	}
	Ok(())
}

#[tokio::test]
async fn preview_serves_the_stitched_studio_document() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write(
		"manifest.json",
		br#"{"name":"Brand","cards":[{"file":"index.html","title":"Overview","group":"Overview"},{"file":"preview/a.html","title":"Actions","group":"Foundations"}]}"#,
	)?;
	fx.write("tokens.css", b":root{}")?;
	fx.write("components/bundle.js", b"1;")?;
	fx.write(
		"index.html",
		b"<!doctype html><html><head><link rel=\"stylesheet\" href=\"tokens.css\"></head>\
			<body><h1>One</h1></body></html>",
	)?;
	fx.write(
		"preview/a.html",
		b"<!doctype html><html><head><link rel=\"stylesheet\" href=\"../tokens.css\">\
			<style>html,body{margin:0}</style></head><body><h1>Two</h1>\
			<script src=\"../components/bundle.js\"></script></body></html>",
	)?;

	let (status, headers, body) = call(&fx.app, fx.preview_request("__studio.html?t=1")?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "content-type").as_deref(), Some("text/html"));
	assert_eq!(header(&headers, "cache-control").as_deref(), Some("no-store"));
	assert_eq!(header(&headers, "content-security-policy").as_deref(), Some(PREVIEW_CSP));
	assert!(header(&headers, "x-frame-options").is_none());

	let html = String::from_utf8(body).map_err(|e| crate::Error::Config(e.to_string()))?;
	assert!(html.contains("id=\"ds-section-0\""));
	assert!(html.contains("id=\"ds-section-1\""));
	// the shared stylesheet is emitted once for both cards
	assert_eq!(html.matches("href=\"tokens.css\"").count(), 1);
	assert_eq!(html.matches("src=\"components/bundle.js\"").count(), 1);
	Ok(())
}

#[tokio::test]
async fn preview_serves_the_canvas_document() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write(
		"canvas.json",
		br#"{"artboards":[{"file":"pages/home.html","title":"Home","x":0,"y":-40,"w":1440,"h":900},{"file":"missing.html"}],"annotations":[{"x":1520,"y":-300,"w":240,"text":"Directions","kind":"title1"}]}"#,
	)?;
	fx.write("pages/home.html", b"<!doctype html><h1>home</h1>")?;

	let (status, headers, body) = call(&fx.app, fx.preview_request("__canvas.json?t=1")?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "content-type").as_deref(), Some("application/json"));
	assert_eq!(header(&headers, "cache-control").as_deref(), Some("no-store"));
	assert_eq!(header(&headers, "content-security-policy").as_deref(), Some(PREVIEW_CSP));
	assert!(header(&headers, "x-frame-options").is_none());

	let json: Value = serde_json::from_slice(&body).map_err(|e| {
		crate::Error::Config(format!(
			"bad canvas response: {}",
			crate::utils::json_error_location(&e)
		))
	})?;
	let artboards = json["artboards"]
		.as_array()
		.ok_or_else(|| crate::Error::Config("canvas response has no artboards".to_string()))?;
	assert_eq!(artboards.len(), 1);
	assert_eq!(artboards[0]["file"], "pages/home.html");
	assert_eq!(artboards[0]["title"], "Home");
	assert_eq!(artboards[0]["y"], -40);
	assert_eq!(artboards[0]["w"], 1440);
	assert_eq!(json["annotations"][0]["text"], "Directions");

	// the artboard page itself is served through the same token path
	let (status, headers, body) = call(&fx.app, fx.preview_request("pages/home.html?t=2")?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "content-type").as_deref(), Some("text/html"));
	assert_eq!(body, b"<!doctype html><h1>home</h1>");
	Ok(())
}

#[tokio::test]
async fn preview_pages_receive_the_bridge_only_when_requested() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("pages/home.html", b"<!doctype html><body><h1>home</h1></body></html>")?;
	fx.write("style.css", b"body{}")?;

	// a plain preview request (and any other query flags) stays untouched
	for path in ["pages/home.html", "pages/home.html?t=1", "pages/home.html?t=1&other=1"] {
		let (status, _, body) = call(&fx.app, fx.preview_request(path)?).await?;
		assert_eq!(status, StatusCode::OK, "{path}");
		assert_eq!(body, b"<!doctype html><body><h1>home</h1></body></html>", "{path}");
	}

	// canvas frames opt into the wheel/gesture relay, injected before </body>
	let (status, _, body) =
		call(&fx.app, fx.preview_request("pages/home.html?t=1&canvas=1")?).await?;
	assert_eq!(status, StatusCode::OK);
	let html = String::from_utf8(body).map_err(|e| crate::Error::Config(e.to_string()))?;
	assert!(html.starts_with("<!doctype html><body><h1>home</h1><script>"));
	assert!(html.ends_with("</script></body></html>"));
	assert!(html.contains("frammy:canvas-wheel"));
	assert!(html.contains("frammy:preview-scroll"));
	assert!(html.contains("frammy:pick-mode"));
	assert!(html.contains("frammy:pick-hover"));
	assert!(html.contains("frammy:pick-select"));

	// the single preview frame opts into the scroll relay with its own flag
	let (status, _, body) =
		call(&fx.app, fx.preview_request("pages/home.html?t=1&scroll=1")?).await?;
	assert_eq!(status, StatusCode::OK);
	let html = String::from_utf8(body).map_err(|e| crate::Error::Config(e.to_string()))?;
	assert!(html.starts_with("<!doctype html><body><h1>home</h1><script>"));
	assert!(html.ends_with("</script></body></html>"));
	assert!(html.contains("frammy:preview-scroll"));
	assert!(html.contains("frammy:preview-restore-scroll"));
	assert!(html.contains("frammy:pick-mode"));
	assert!(html.contains("frammy:pick-hover"));
	assert!(html.contains("frammy:pick-select"));

	// a page without a body tag gets the script appended after its content
	fx.write("fragment.html", b"<h1>fragment</h1>")?;
	let (status, _, body) = call(&fx.app, fx.preview_request("fragment.html?canvas=1")?).await?;
	assert_eq!(status, StatusCode::OK);
	let html = String::from_utf8(body).map_err(|e| crate::Error::Config(e.to_string()))?;
	assert!(html.starts_with("<h1>fragment</h1><script>"));

	// non-HTML files are never rewritten
	let (status, _, body) = call(&fx.app, fx.preview_request("style.css?canvas=1")?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(body, b"body{}");
	Ok(())
}

#[tokio::test]
async fn preview_canvas_is_not_found_without_a_canvas_file() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("index.html", b"<!doctype html><h1>plain</h1>")?;

	let (status, headers, _) = call(&fx.app, fx.preview_request("__canvas.json?t=1")?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(header(&headers, "content-security-policy").as_deref(), Some(PREVIEW_CSP));
	assert!(header(&headers, "x-frame-options").is_none());

	// the canvas path is behind the same preview token as every other file
	let (status, _, _) =
		call(&fx.app, fx.preview_request_with(fx.artifact_id, "not-a-token", "__canvas.json")?)
			.await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	Ok(())
}

#[tokio::test]
async fn preview_rejects_traversal_symlinks_and_directory_listing() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("index.html", b"<h1>ok</h1>")?;
	fx.write("assets/app.css", b"body{}")?;

	// a real file immediately outside the artifact folder, reached only by
	// escaping it — never served
	let escape_rel = format!("{}/artifacts/escape.txt", fx.user_id);
	write_test_file(fx.state.data_dir.as_str(), &escape_rel, b"secret")?;
	let escape_path = format!("{}/{escape_rel}", fx.state.data_dir.as_str());
	std::os::unix::fs::symlink(&escape_path, format!("{}/link.txt", fx.folder))?;

	for path in [
		"../escape.txt",
		"%2e%2e/escape.txt",
		"%2e%2e%2fescape.txt",
		"assets/%2e%2e/%2e%2e/escape.txt",
		"assets/../../escape.txt",
		"link.txt",
		"assets",
		"assets/",
		"missing.html",
	] {
		let (status, _, body) = call(&fx.app, fx.preview_request(path)?).await?;
		assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
		assert_ne!(body, b"secret", "{path}");
	}
	Ok(())
}

#[tokio::test]
async fn preview_is_scoped_to_the_owner() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("index.html", b"<h1>mine</h1>")?;

	let other = seed_user(&fx.state.db, UserId::new());
	let foreign = create_artifact(
		&fx.state.db,
		&fx.state.data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		other,
		design_payload("Theirs")?,
	)?;
	let foreign_folder = artifact_dir(&fx.state.data_dir, other, foreign.id)?;
	write_test_file(foreign_folder.as_ref().as_str(), "index.html", b"<h1>theirs</h1>")?;

	// a token minted for the owner's artifact does not open a foreign artifact
	let (status, _, body) =
		call(&fx.app, fx.preview_request_with(foreign.id, &fx.preview_token, "index.html")?)
			.await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_ne!(body, b"<h1>theirs</h1>");

	// minting a token for a foreign artifact reads as not found
	let mint = Request::builder()
		.method("POST")
		.uri(format!("/api/v1/artifacts/{}/preview-token", foreign.id))
		.header("origin", TEST_ORIGIN)
		.header("cookie", &fx.cookie)
		.extension(connect_info())
		.body(Body::empty())
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, headers, _) = call(&fx.app, mint).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(header(&headers, "set-cookie"), None);

	// a soft-deleted artifact is gone from the preview too
	delete_artifact(&fx.state.db, fx.user_id, fx.artifact_id)?;
	let (status, _, _) = call(&fx.app, fx.preview_request("index.html")?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	Ok(())
}

#[tokio::test]
async fn preview_requires_authentication() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("index.html", b"<h1>mine</h1>")?;

	// a bogus token is rejected with the preview framing headers
	let (status, headers, _) =
		call(&fx.app, fx.preview_request_with(fx.artifact_id, "not-a-token", "index.html")?)
			.await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(header(&headers, "x-frame-options"), None);
	assert_eq!(header(&headers, "content-security-policy").as_deref(), Some(PREVIEW_CSP));

	// the session cookie alone does not authenticate the preview route
	let uri = format!("/api/v1/artifacts/{}/preview/index.html", fx.artifact_id);
	let (status, _, _) = call(&fx.app, get_request(&uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);

	// the preview token does not authenticate any normal API route as a session
	let session = format!("jwt_token={}", fx.preview_token);
	let (status, _, _) = call(&fx.app, get_request("/api/v1/artifacts", Some(&session))?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	Ok(())
}

#[tokio::test]
async fn preview_token_is_minted_as_json_not_a_cookie() -> crate::Result<()> {
	let fx = fixture().await?;
	let token = mint_preview_token(&fx.app, &fx.cookie, fx.artifact_id).await?;
	assert!(!token.is_empty());
	Ok(())
}

#[tokio::test]
async fn preview_token_is_single_active_and_revocable() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("index.html", b"<h1>live</h1>")?;
	let old = fx.preview_token.clone();

	// A fresh mint replaces the live token id; the old token is dead at once.
	let fresh = mint_preview_token(&fx.app, &fx.cookie, fx.artifact_id).await?;
	assert_ne!(old, fresh);
	let (status, _, _) =
		call(&fx.app, fx.preview_request_with(fx.artifact_id, &old, "index.html")?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	let (status, _, _) =
		call(&fx.app, fx.preview_request_with(fx.artifact_id, &fresh, "index.html")?).await?;
	assert_eq!(status, StatusCode::OK);

	// Revoking deletes the live token id; the token stops working immediately.
	let revoke = Request::builder()
		.method("DELETE")
		.uri(format!("/api/v1/artifacts/{}/preview-token", fx.artifact_id))
		.header("origin", TEST_ORIGIN)
		.header("cookie", &fx.cookie)
		.extension(connect_info())
		.body(Body::empty())
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, _, _) = call(&fx.app, revoke).await?;
	assert_eq!(status, StatusCode::NO_CONTENT);
	let (status, _, _) =
		call(&fx.app, fx.preview_request_with(fx.artifact_id, &fresh, "index.html")?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);

	// Revoking a foreign/unknown artifact reads as not found.
	let unknown = ArtifactId::new();
	let revoke_unknown = Request::builder()
		.method("DELETE")
		.uri(format!("/api/v1/artifacts/{unknown}/preview-token"))
		.header("origin", TEST_ORIGIN)
		.header("cookie", &fx.cookie)
		.extension(connect_info())
		.body(Body::empty())
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, _, _) = call(&fx.app, revoke_unknown).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);

	// Revoking without a session is rejected.
	let revoke_unauthed = Request::builder()
		.method("DELETE")
		.uri(format!("/api/v1/artifacts/{}/preview-token", fx.artifact_id))
		.header("origin", TEST_ORIGIN)
		.extension(connect_info())
		.body(Body::empty())
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, _, _) = call(&fx.app, revoke_unauthed).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	Ok(())
}

#[tokio::test]
async fn preview_route_is_frameable_and_other_routes_keep_global_headers() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("index.html", b"<h1>hi</h1>")?;

	let (status, headers, _) = call(&fx.app, fx.preview_request("index.html")?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "x-frame-options"), None);
	assert_eq!(header(&headers, "content-security-policy").as_deref(), Some(PREVIEW_CSP));
	assert_eq!(header(&headers, "x-content-type-options").as_deref(), Some("nosniff"));
	assert_eq!(header(&headers, "referrer-policy").as_deref(), Some("no-referrer"));
	assert_eq!(
		header(&headers, "permissions-policy").as_deref(),
		Some("geolocation=(), camera=(), microphone=()")
	);
	assert_eq!(header(&headers, "x-robots-tag").as_deref(), Some("noindex, nofollow"));

	// a preview 404 keeps the same frameable headers so the iframe can show it
	let (status, headers, _) = call(&fx.app, fx.preview_request("missing.html")?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(header(&headers, "x-frame-options"), None);
	assert_eq!(header(&headers, "content-security-policy").as_deref(), Some(PREVIEW_CSP));

	// other routes keep the global DENY + app CSP
	let (status, headers, _) = call(&fx.app, get_request("/healthcheck", None)?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "x-frame-options").as_deref(), Some("DENY"));
	assert_eq!(header(&headers, "content-security-policy").as_deref(), Some(APP_CSP));

	let uri = format!("/api/v1/artifacts/{}", fx.artifact_id);
	let (status, headers, _) = call(&fx.app, get_request(&uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "x-frame-options").as_deref(), Some("DENY"));
	assert_eq!(header(&headers, "content-security-policy").as_deref(), Some(APP_CSP));
	Ok(())
}

// --- Artifact thumbnails ---

fn set_artifact_mtime(fx: &Fixture, name: &str, secs: u64) -> crate::Result<()> {
	let path = format!("{}/{name}", fx.folder);
	let file = std::fs::File::options().write(true).open(path)?;
	file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))?;
	Ok(())
}

#[tokio::test]
async fn thumbnail_serves_a_fresh_stored_png_with_half_day_cache() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write("index.html", b"<h1>design</h1>")?;
	fx.write(".thumbnail.png", b"stored-png")?;
	set_artifact_mtime(&fx, "index.html", 1_000)?;
	set_artifact_mtime(&fx, ".thumbnail.png", 2_000)?;

	let uri = format!("/api/v1/artifacts/{}/thumbnail", fx.artifact_id);
	let (status, headers, body) = call(&fx.app, get_request(&uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "content-type").as_deref(), Some("image/png"));
	assert_eq!(header(&headers, "cache-control").as_deref(), Some(THUMBNAIL_CACHE_CONTROL));
	assert_eq!(body, b"stored-png");

	// HEAD gets the same headers without a body.
	let head = Request::builder()
		.method("HEAD")
		.uri(&uri)
		.header("cookie", &fx.cookie)
		.extension(connect_info())
		.body(Body::empty())
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, headers, body) = call(&fx.app, head).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "content-type").as_deref(), Some("image/png"));
	assert_eq!(header(&headers, "cache-control").as_deref(), Some(THUMBNAIL_CACHE_CONTROL));
	assert!(body.is_empty());
	Ok(())
}

#[tokio::test]
async fn thumbnail_stale_without_a_page_is_not_found() -> crate::Result<()> {
	let fx = fixture().await?;
	fx.write(".thumbnail.png", b"stale-png")?;
	fx.write("style.css", b"body{}")?;
	set_artifact_mtime(&fx, ".thumbnail.png", 1_000)?;
	set_artifact_mtime(&fx, "style.css", 2_000)?;

	let uri = format!("/api/v1/artifacts/{}/thumbnail", fx.artifact_id);
	let (status, headers, body) = call(&fx.app, get_request(&uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(header(&headers, "cache-control").as_deref(), Some("no-store"));
	assert_ne!(body, b"stale-png");
	Ok(())
}

#[tokio::test]
async fn thumbnail_is_not_found_for_empty_foreign_deleted_and_unauthenticated() -> crate::Result<()>
{
	let fx = fixture().await?;
	let uri = format!("/api/v1/artifacts/{}/thumbnail", fx.artifact_id);

	let (status, headers, body) = call(&fx.app, get_request(&uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(header(&headers, "cache-control").as_deref(), Some("no-store"));
	assert!(body.is_empty());

	let (status, _, _) = call(&fx.app, get_request(&uri, None)?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);

	let other = seed_user(&fx.state.db, UserId::new());
	let foreign = create_artifact(
		&fx.state.db,
		&fx.state.data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		other,
		design_payload("Theirs")?,
	)?;
	let foreign_folder = artifact_dir(&fx.state.data_dir, other, foreign.id)?;
	write_test_file(foreign_folder.as_ref().as_str(), "index.html", b"<h1>theirs</h1>")?;
	write_test_file(foreign_folder.as_ref().as_str(), ".thumbnail.png", b"theirs-png")?;
	let foreign_uri = format!("/api/v1/artifacts/{}/thumbnail", foreign.id);
	let (status, _, body) = call(&fx.app, get_request(&foreign_uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_ne!(body, b"theirs-png");

	delete_artifact(&fx.state.db, fx.user_id, fx.artifact_id)?;
	let (status, _, _) = call(&fx.app, get_request(&uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	Ok(())
}

// --- Artifact links ---

async fn authed_json_request(
	fx: &Fixture,
	method: &str,
	uri: &str,
	body: Option<&str>,
) -> crate::Result<Request<Body>> {
	let mut builder = Request::builder()
		.method(method)
		.uri(uri)
		.header("origin", TEST_ORIGIN)
		.header("cookie", fx.cookie.as_str())
		.header("content-type", "application/json")
		.extension(connect_info());
	let body = match body {
		Some(json) => Body::from(json.to_string()),
		None => Body::empty(),
	};
	builder.body(body).map_err(|e| crate::Error::Config(e.to_string()))
}

/// Creates an artifact through the API and returns its id.
async fn create_artifact_via_api(fx: &Fixture, body: &str) -> crate::Result<ArtifactId> {
	let (status, _, resp) =
		call(&fx.app, authed_json_request(fx, "POST", "/api/v1/artifacts", Some(body)).await?)
			.await?;
	assert_eq!(status, StatusCode::CREATED);
	let json: Value = serde_json::from_slice(&resp).map_err(|e| {
		crate::Error::Config(format!(
			"bad artifact response: {}",
			crate::utils::json_error_location(&e)
		))
	})?;
	ArtifactId::parse(
		json["id"]
			.as_str()
			.ok_or_else(|| crate::Error::Config("artifact response has no id".to_string()))?,
	)
	.map_err(|e| crate::Error::Config(e.to_string()))
}

#[tokio::test]
async fn artifact_links_round_trip_through_the_api() -> crate::Result<()> {
	let fx = fixture().await?;

	// a second artifact to link in (a design system, to prove cross-kind)
	let system_id =
		create_artifact_via_api(&fx, r#"{"title":"Design system","kind":"design_system"}"#).await?;

	let base = format!("/api/v1/artifacts/{}", fx.artifact_id);

	// self-link refused, unknown target not found, good link created twice idempotently
	let (status, _, _) = call(
		&fx.app,
		authed_json_request(
			&fx,
			"POST",
			&format!("{base}/links"),
			Some(&format!(r#"{{"to_id":"{}"}}"#, fx.artifact_id)),
		)
		.await?,
	)
	.await?;
	assert_eq!(status, StatusCode::BAD_REQUEST);

	let unknown = ArtifactId::new();
	let (status, _, _) = call(
		&fx.app,
		authed_json_request(
			&fx,
			"POST",
			&format!("{base}/links"),
			Some(&format!(r#"{{"to_id":"{unknown}"}}"#)),
		)
		.await?,
	)
	.await?;
	assert_eq!(status, StatusCode::NOT_FOUND);

	for _ in 0..2 {
		let (status, _, _) = call(
			&fx.app,
			authed_json_request(
				&fx,
				"POST",
				&format!("{base}/links"),
				Some(&format!(r#"{{"to_id":"{system_id}"}}"#)),
			)
			.await?,
		)
		.await?;
		assert_eq!(status, StatusCode::NO_CONTENT);
	}

	// an artifact carries at most one link: a second target reads as a conflict
	let second =
		create_artifact_via_api(&fx, r#"{"title":"Another system","kind":"design_system"}"#)
			.await?;
	let (status, _, _) = call(
		&fx.app,
		authed_json_request(
			&fx,
			"POST",
			&format!("{base}/links"),
			Some(&format!(r#"{{"to_id":"{second}"}}"#)),
		)
		.await?,
	)
	.await?;
	assert_eq!(status, StatusCode::CONFLICT);

	let (status, _, body) =
		call(&fx.app, get_request(&format!("{base}/links"), Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::OK);
	let links: Value = serde_json::from_slice(&body).map_err(|e| {
		crate::Error::Config(format!(
			"bad links response: {}",
			crate::utils::json_error_location(&e)
		))
	})?;
	let items = links.as_array().expect("links array");
	assert_eq!(items.len(), 1);
	assert_eq!(items[0]["id"].as_str(), Some(system_id.to_string().as_str()));
	assert_eq!(items[0]["kind"].as_str(), Some("design_system"));
	assert_eq!(items[0]["title"].as_str(), Some("Design system"));

	// removing works once; the second delete reads as not found
	let remove_uri = format!("{base}/links/{system_id}");
	let (status, _, _) =
		call(&fx.app, authed_json_request(&fx, "DELETE", &remove_uri, None).await?).await?;
	assert_eq!(status, StatusCode::NO_CONTENT);
	let (status, _, _) =
		call(&fx.app, authed_json_request(&fx, "DELETE", &remove_uri, None).await?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);

	// the links route of a foreign/unknown artifact reads as not found too
	let (status, _, _) = call(
		&fx.app,
		get_request(&format!("/api/v1/artifacts/{unknown}/links"), Some(&fx.cookie))?,
	)
	.await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	Ok(())
}
