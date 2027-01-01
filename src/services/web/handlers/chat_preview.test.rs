use crate::{
	core::{
		handlers::chat::conversations::workspace_dir,
		models::{auth::UserId, chat::conversations::ConversationId},
	},
	services::web::{
		HttpServerState,
		middleware::security_headers,
		routes,
		tests::{TEST_ORIGIN, TEST_SETUP_TOKEN, test_state},
	},
	utils::TestDir,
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

struct Fixture {
	state: HttpServerState,
	app: Router,
	_dir: TestDir,
	cookie: String,
	preview_token: String,
	conversation_id: ConversationId,
	user_id: UserId,
}

impl Fixture {
	fn preview_request(&self, path_and_query: &str) -> crate::Result<Request<Body>> {
		let uri = format!(
			"/api/v1/conversations/{}/preview/{}/{}",
			self.conversation_id, self.preview_token, path_and_query
		);
		get_request(&uri, None)
	}
}

async fn mint_workspace_preview_token(
	app: &Router,
	cookie: &str,
	conversation_id: ConversationId,
) -> crate::Result<String> {
	let req = Request::builder()
		.method("POST")
		.uri(format!("/api/v1/conversations/{conversation_id}/preview-token"))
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
	crate::utils::seed_openrouter_settings(&state.db).unwrap();
	let app = app(&state);
	let cookie = login(&app).await?;

	let req = Request::builder()
		.method("POST")
		.uri("/api/v1/conversations")
		.header("origin", TEST_ORIGIN)
		.header("cookie", &cookie)
		.header("content-type", "application/json")
		.extension(connect_info())
		.body(Body::from(r#"{"provider":"openrouter","model":"openai/gpt-4o-mini"}"#))
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, _, body) = call(&app, req).await?;
	assert_eq!(status, StatusCode::CREATED);
	let json: Value = serde_json::from_slice(&body).map_err(|e| {
		crate::Error::Config(format!(
			"bad conversation response: {}",
			crate::utils::json_error_location(&e)
		))
	})?;
	let id = json["id"]
		.as_str()
		.ok_or_else(|| crate::Error::Config("conversation response has no id".to_string()))?;
	let conversation_id =
		ConversationId::parse(id).map_err(|e| crate::Error::Config(e.to_string()))?;
	let user_id = json["user_id"]
		.as_str()
		.ok_or_else(|| crate::Error::Config("conversation response has no user_id".to_string()))?;
	let user_id = UserId::parse(user_id).map_err(|e| crate::Error::Config(e.to_string()))?;

	// The shared mockup and a relative asset, in the conversation workspace.
	let workspace = workspace_dir(&state.data_dir, user_id, conversation_id)?;
	let folder = workspace.as_str();
	crate::utils::write_test_file(folder, "mock.html", b"<h1>mock</h1><script>1+1</script>")?;
	crate::utils::write_test_file(folder, "assets/app.css", b"body{color:red}")?;
	let preview_token = mint_workspace_preview_token(&app, &cookie, conversation_id).await?;

	Ok(Fixture {
		state,
		app,
		_dir: dir,
		cookie,
		preview_token,
		conversation_id,
		user_id,
	})
}

#[tokio::test]
async fn workspace_preview_serves_the_shared_file_inline_with_preview_headers() -> crate::Result<()>
{
	let fx = fixture().await?;

	// the concrete shared file, with a cache-busting query that must be ignored
	let (status, headers, body) = call(&fx.app, fx.preview_request("mock.html?t=1")?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "content-type"), Some("text/html".to_string()));
	assert_eq!(header(&headers, "cache-control"), Some("no-store".to_string()));
	// inline serving: no content-disposition attachment override
	assert_eq!(header(&headers, "content-disposition"), None);
	// the frameable exception: no X-Frame-Options, the preview CSP
	assert_eq!(header(&headers, "x-frame-options"), None);
	assert_eq!(header(&headers, "content-security-policy"), Some(PREVIEW_CSP.to_string()));
	assert_eq!(body, b"<h1>mock</h1><script>1+1</script>");

	// a relative asset keeps working through the same token path
	let (status, headers, body) = call(&fx.app, fx.preview_request("assets/app.css")?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "content-type"), Some("text/css".to_string()));
	assert_eq!(body, b"body{color:red}");
	Ok(())
}

#[tokio::test]
async fn workspace_preview_rejects_traversal_symlinks_and_missing_files() -> crate::Result<()> {
	let fx = fixture().await?;

	// a real file outside the workspace, reachable only by escaping it
	let escape_rel = format!("{}/workspaces/escape.txt", fx.user_id);
	crate::utils::write_test_file(fx.state.data_dir.as_str(), &escape_rel, b"secret")?;
	let escape_path = format!("{}/{escape_rel}", fx.state.data_dir.as_str());
	let folder = workspace_dir(&fx.state.data_dir, fx.user_id, fx.conversation_id)?;
	let folder = folder.as_str();
	std::os::unix::fs::symlink(&escape_path, format!("{folder}/link.txt"))?;

	for raw_path in ["../escape.txt", "assets/../../escape.txt", "link.txt", "assets", "nope.html"]
	{
		let (status, _, _) = call(&fx.app, fx.preview_request(raw_path)?).await?;
		assert_eq!(status, StatusCode::NOT_FOUND, "{raw_path}");
	}
	Ok(())
}

#[tokio::test]
async fn workspace_preview_is_scoped_to_the_token_conversation() -> crate::Result<()> {
	let fx = fixture().await?;

	// the same token against a sibling conversation id does not open it
	let stranger = ConversationId::new();
	let uri = format!("/api/v1/conversations/{stranger}/preview/{}/mock.html", fx.preview_token);
	let (status, _, _) = call(&fx.app, get_request(&uri, None)?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);

	// a mint for another user's (here: unknown) conversation reads as not found
	let req = Request::builder()
		.method("POST")
		.uri(format!("/api/v1/conversations/{stranger}/preview-token"))
		.header("origin", TEST_ORIGIN)
		.header("cookie", &fx.cookie)
		.extension(connect_info())
		.body(Body::empty())
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, _, _) = call(&fx.app, req).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	Ok(())
}

#[tokio::test]
async fn workspace_preview_token_is_single_active_and_revocable() -> crate::Result<()> {
	let fx = fixture().await?;

	let old = fx.preview_token.clone();
	let fresh = mint_workspace_preview_token(&fx.app, &fx.cookie, fx.conversation_id).await?;

	// the previous mint stops working once a newer one exists
	let uri = format!("/api/v1/conversations/{}/preview/{old}/mock.html", fx.conversation_id);
	let (status, _, _) = call(&fx.app, get_request(&uri, None)?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	let uri = format!("/api/v1/conversations/{}/preview/{fresh}/mock.html", fx.conversation_id);
	let (status, _, _) = call(&fx.app, get_request(&uri, None)?).await?;
	assert_eq!(status, StatusCode::OK);

	// revocation kills the live token
	let req = Request::builder()
		.method("DELETE")
		.uri(format!("/api/v1/conversations/{}/preview-token", fx.conversation_id))
		.header("origin", TEST_ORIGIN)
		.header("cookie", &fx.cookie)
		.extension(connect_info())
		.body(Body::empty())
		.map_err(|e| crate::Error::Config(e.to_string()))?;
	let (status, _, _) = call(&fx.app, req).await?;
	assert_eq!(status, StatusCode::NO_CONTENT);
	let uri = format!("/api/v1/conversations/{}/preview/{fresh}/mock.html", fx.conversation_id);
	let (status, _, _) = call(&fx.app, get_request(&uri, None)?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	Ok(())
}

#[tokio::test]
async fn workspace_preview_requires_the_token_and_never_becomes_a_session() -> crate::Result<()> {
	let fx = fixture().await?;

	// the session cookie alone does not authenticate the preview route
	let uri = format!("/api/v1/conversations/{}/preview/mock.html", fx.conversation_id);
	let (status, _, _) = call(&fx.app, get_request(&uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);

	// the preview token does not authenticate any normal API route as a session
	let session = format!("jwt_token={}", fx.preview_token);
	let (status, _, _) =
		call(&fx.app, get_request("/api/v1/conversations", Some(&session))?).await?;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	Ok(())
}

#[tokio::test]
async fn workspace_preview_rejections_keep_the_frameable_headers() -> crate::Result<()> {
	let fx = fixture().await?;

	// a preview 404 keeps the same frameable headers so the iframe can show it
	let (status, headers, _) = call(&fx.app, fx.preview_request("missing.html")?).await?;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(header(&headers, "x-frame-options"), None);
	assert_eq!(header(&headers, "content-security-policy"), Some(PREVIEW_CSP.to_string()));
	Ok(())
}

#[tokio::test]
async fn workspace_preview_never_leaks_on_plain_routes_and_keeps_app_headers() -> crate::Result<()>
{
	let fx = fixture().await?;

	// the regular file route keeps the app headers and its own disposition
	let uri = format!("/api/v1/conversations/{}/files/mock.html", fx.conversation_id);
	let (status, headers, _) = call(&fx.app, get_request(&uri, Some(&fx.cookie))?).await?;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(header(&headers, "x-frame-options"), Some("DENY".to_string()));
	assert_eq!(header(&headers, "content-security-policy"), Some(APP_CSP.to_string()));
	assert_eq!(
		header(&headers, "content-disposition"),
		Some("attachment; filename=\"mock.html\"".to_string())
	);
	Ok(())
}
