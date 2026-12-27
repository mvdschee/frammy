// Route-level regression tests for the pentest remediation: JSON body
// rejections must never leak serde internals (CWE-209), and the public login
// limiter must fire at its configured threshold with a Retry-After hint.
use crate::{
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::chat::stream_hub::StreamRegistry,
		models::{
			auth::{JwtSecret, TokenHash, User},
			config::{AssetsDir, DataDir, TrustProxy},
			filesystem::SafePath,
		},
	},
	repository::{
		cache::CacheRepository,
		db::{Database, DbValue},
		schemas,
	},
	services::web::{HttpServerState, routes},
	utils::TestDir,
};
use axum::{
	Router,
	body::{Body, to_bytes},
	http::{HeaderMap, Request, StatusCode},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

const GENERIC_BODY: &str = r#"{"error":"invalid request body"}"#;
const RATE_LIMITED_BODY: &str = r#"{"error":"too many requests, try again later"}"#;
pub const TEST_SETUP_TOKEN: &str =
	"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn test_setup_hash() -> TokenHash {
	TokenHash::new(hex::encode(Sha256::digest(TEST_SETUP_TOKEN.as_bytes())))
}

/// A state over a fresh encrypted temp store; all fields are pub, so tests
/// assemble it directly instead of going through `Config`/env. The returned
/// `TestDir` removes the whole store on drop, so nothing accumulates between
/// runs.
pub fn test_state(trust_proxy: bool) -> (HttpServerState, TestDir) {
	let dir = TestDir::named(&format!("frammy-web-test-{}", Uuid::new_v4())).unwrap();
	let dir_str = dir.path_str().into_owned();

	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}")).unwrap(),
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}")).unwrap(),
	)
	.unwrap();

	let state = HttpServerState {
		db: Arc::new(db),
		cache: Arc::new(CacheRepository::new()),
		data_dir: Arc::new(DataDir::try_new(&dir_str).unwrap()),
		jwt_secret: JwtSecret::try_new("t".repeat(64)).unwrap(),
		setup_token_hash: Some(test_setup_hash()),
		cors_origins: Arc::new(vec!["http://localhost:3000".to_owned()]),
		cookie_secure: false,
		trust_proxy: TrustProxy::try_new(if trust_proxy {
			"true"
		} else {
			"false"
		})
		.unwrap(),
		assets_dir: AssetsDir::try_new(&dir_str).unwrap(),
		local_models_url: None,
		streams: Arc::new(StreamRegistry::default()),
	};
	(state, dir)
}

fn app(state: &HttpServerState) -> Router {
	routes::router(state).with_state(state.clone())
}

/// POST /api/v1/auth/login with an arbitrary body; oneshot requests carry no
/// ConnectInfo normally (that is `into_make_service_with_connect_info`'s
/// job), so it is injected here — all calls share one IP in the limiter.
fn login(body: &str, content_type: Option<&str>) -> Request<Body> {
	let mut builder = Request::builder().method("POST").uri("/api/v1/auth/login").extension(
		axum::extract::ConnectInfo("10.0.0.1:50000".parse::<std::net::SocketAddr>().unwrap()),
	);
	if let Some(ct) = content_type {
		builder = builder.header("content-type", ct);
	}
	builder.body(Body::from(body.to_owned())).unwrap()
}

async fn call(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, String) {
	let res = app.clone().oneshot(req).await.unwrap();
	let status = res.status();
	let headers = res.headers().clone();
	let body = to_bytes(res.into_body(), 64 * 1024).await.unwrap();
	let body = String::from_utf8(body.to_vec()).unwrap_or_default();
	(status, headers, body)
}

#[tokio::test]
async fn malformed_json_is_rejected_without_leaking_the_parser() {
	let (state, _dir) = test_state(false);
	let app = app(&state);

	let (status, _, body) = call(&app, login("{", Some("application/json"))).await;
	assert_eq!(status, StatusCode::BAD_REQUEST);
	assert_eq!(body, GENERIC_BODY);
}

#[tokio::test]
async fn wrong_typed_field_is_rejected_without_leaking_the_schema() {
	let (state, _dir) = test_state(false);
	let app = app(&state);

	let (status, _, body) = call(
		&app,
		login(r#"{"email": ["a", "b"], "password": "hunter2hunter2"}"#, Some("application/json")),
	)
	.await;
	assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
	assert_eq!(body, GENERIC_BODY);
}

#[tokio::test]
async fn missing_content_type_is_rejected_without_leaking_the_expectation() {
	let (state, _dir) = test_state(false);
	let app = app(&state);

	let (status, _, body) =
		call(&app, login(r#"{"email": "user@example.com", "password": "hunter2hunter2"}"#, None))
			.await;
	assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
	assert_eq!(body, GENERIC_BODY);
}

#[tokio::test]
async fn login_burst_hits_the_limit_with_retry_after() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let make = || {
		login(
			&format!(
				r#"{{"email":"user@example.com","password":"hunter2hunter2","setup_token":"{TEST_SETUP_TOKEN}"}}"#
			),
			Some("application/json"),
		)
	};

	// High tier on POST /auth/login is 5/min: five pass (the first one
	// creates the first-run admin account, the rest re-login as it), the
	// sixth is throttled.
	for _ in 0..5 {
		let (status, _, _) = call(&app, make()).await;
		assert_ne!(status, StatusCode::TOO_MANY_REQUESTS);
	}

	let (status, headers, body) = call(&app, make()).await;
	assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
	assert_eq!(body, RATE_LIMITED_BODY);
	assert!(headers.contains_key("Retry-After"), "429 without Retry-After");
}

fn cookie_from(headers: &HeaderMap, name: &str) -> String {
	headers
		.get_all("set-cookie")
		.iter()
		.filter_map(|v| v.to_str().ok())
		.find(|v| v.starts_with(name))
		.and_then(|v| v.split(';').next())
		.unwrap()
		.to_owned()
}

fn get_me(jwt_cookie: &str) -> Request<Body> {
	Request::builder()
		.method("GET")
		.uri("/api/v1/auth/me")
		.header("cookie", jwt_cookie)
		.body(Body::empty())
		.unwrap()
}

fn post_logout(jwt_cookie: &str, refresh_cookie: &str) -> Request<Body> {
	Request::builder()
		.method("POST")
		.uri("/api/v1/auth/logout")
		.header("cookie", format!("{jwt_cookie}; {refresh_cookie}"))
		.body(Body::empty())
		.unwrap()
}

fn request(method: &str, uri: &str, body: Option<&str>, cookie: Option<&str>) -> Request<Body> {
	let mut builder = Request::builder().method(method).uri(uri).extension(
		axum::extract::ConnectInfo("10.0.0.1:50000".parse::<std::net::SocketAddr>().unwrap()),
	);
	if body.is_some() {
		builder = builder.header("content-type", "application/json");
	}
	if let Some(cookie) = cookie {
		builder = builder.header("cookie", cookie);
	}
	builder.body(body.map_or_else(Body::empty, |body| Body::from(body.to_owned()))).unwrap()
}

async fn create_admin(app: &Router) -> String {
	let (status, headers, _) = call(
		app,
		login(
			&format!(
				r#"{{"email":"admin@example.com","password":"hunter2hunter2","setup_token":"{TEST_SETUP_TOKEN}"}}"#
			),
			Some("application/json"),
		),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	cookie_from(&headers, "jwt_token")
}

async fn admin_invite(
	app: &Router,
	admin_cookie: &str,
	email: &str,
) -> (StatusCode, HeaderMap, String) {
	let body = json!({ "email": email }).to_string();
	call(app, request("POST", "/api/v1/admin/whitelist", Some(&body), Some(admin_cookie))).await
}

fn invite_token(body: &str) -> String {
	let value: Value = serde_json::from_str(body).expect("invite JSON");
	value["invite_token"].as_str().expect("invite_token field").to_owned()
}

fn register_request(
	email: &str,
	password: &str,
	invite_token: &str,
	name: Option<&str>,
) -> Request<Body> {
	let mut payload = json!({
		"email": email,
		"password": password,
		"invite_token": invite_token,
	});
	if let Some(name) = name {
		payload["name"] = json!(name);
	}
	let body = payload.to_string();
	request("POST", "/api/v1/auth/register", Some(&body), None)
}

async fn list_whitelist(app: &Router, admin_cookie: &str) -> (StatusCode, String) {
	let (status, _, body) =
		call(app, request("GET", "/api/v1/admin/whitelist", None, Some(admin_cookie))).await;
	(status, body)
}

/// Logout must revoke both token classes server-side (CWE-613): the refresh
/// token by deletion, the access token via its `jti` denylist — a replayed
/// `jwt_token` gets 401 immediately instead of living out its TTL.
#[tokio::test]
async fn logout_revokes_the_access_token() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let make = || {
		login(
			&format!(
				r#"{{"email":"user@example.com","password":"hunter2hunter2","setup_token":"{TEST_SETUP_TOKEN}"}}"#
			),
			Some("application/json"),
		)
	};

	let (_, headers, _) = call(&app, make()).await;
	let jwt = cookie_from(&headers, "jwt_token");
	let refresh = cookie_from(&headers, "refresh_token");

	// The access token works before logout.
	let (status, _, _) = call(&app, get_me(&jwt)).await;
	assert_eq!(status, StatusCode::OK);

	// ... and an independent session of the same identity is unaffected.
	let (_, headers2, _) = call(&app, make()).await;
	let jwt2 = cookie_from(&headers2, "jwt_token");

	let (status, _, _) = call(&app, post_logout(&jwt, &refresh)).await;
	assert_eq!(status, StatusCode::OK);

	// Replaying the pre-logout access token is now rejected.
	let (status, _, _) = call(&app, get_me(&jwt)).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);

	// The other session keeps working: the denylist is per-token (`jti`), not
	// per-identity — logout terminates exactly the logged-out session.
	let (status, _, _) = call(&app, get_me(&jwt2)).await;
	assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn first_admin_requires_the_setup_token() {
	let (state, _dir) = test_state(false);
	let app = app(&state);

	let missing = login(
		r#"{"email":"admin@example.com","password":"hunter2hunter2","name":"Ada"}"#,
		Some("application/json"),
	);
	let (status, _, _) = call(&app, missing).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 0);

	let wrong = login(
		r#"{"email":"admin@example.com","password":"hunter2hunter2","setup_token":"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}"#,
		Some("application/json"),
	);
	let (status, _, _) = call(&app, wrong).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 0);

	let state_probe =
		Request::builder().method("GET").uri("/api/v1/auth/state").body(Body::empty()).unwrap();
	let (status, _, body) = call(&app, state_probe).await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(body, r#"{"first_run":true}"#);
	assert!(!body.contains(TEST_SETUP_TOKEN));

	let setup = login(
		&format!(
			r#"{{"email":"admin@example.com","password":"hunter2hunter2","name":"Ada","setup_token":"{TEST_SETUP_TOKEN}"}}"#
		),
		Some("application/json"),
	);
	let (status, _, _) = call(&app, setup).await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);

	let user = state
		.db
		.get_record::<User>(
			schemas::USERS_FIND_BY_EMAIL,
			vec![DbValue::Text("admin@example.com".to_string())],
		)
		.unwrap()
		.unwrap();
	assert_eq!(user.role.to_string(), "admin");
	assert_eq!(user.name.as_ref().map(|n| n.to_string()), Some("Ada".to_string()));

	// Once the admin exists, ordinary login needs no setup token.
	let normal = login(
		r#"{"email":"admin@example.com","password":"hunter2hunter2"}"#,
		Some("application/json"),
	);
	let (status, _, _) = call(&app, normal).await;
	assert_eq!(status, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_first_setups_cannot_create_two_admins() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let first = login(
		&format!(
			r#"{{"email":"a@example.com","password":"hunter2hunter2","setup_token":"{TEST_SETUP_TOKEN}"}}"#
		),
		Some("application/json"),
	);
	let second = login(
		&format!(
			r#"{{"email":"b@example.com","password":"hunter2hunter2","setup_token":"{TEST_SETUP_TOKEN}"}}"#
		),
		Some("application/json"),
	);
	let ((first_status, _, _), (second_status, _, _)) =
		tokio::join!(call(&app, first), call(&app, second));

	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);
	assert!(
		(first_status == StatusCode::OK) ^ (second_status == StatusCode::OK),
		"exactly one concurrent setup may win, got {first_status} and {second_status}"
	);
}

#[tokio::test]
async fn invite_registers_once_and_replay_is_refused() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let admin = create_admin(&app).await;

	let (status, headers, body) = admin_invite(&app, &admin, "new@example.com").await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(headers.get("cache-control").and_then(|v| v.to_str().ok()), Some("no-store"));
	let token = invite_token(&body);
	assert_eq!(token.len(), 64);
	assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));

	let (status, list_body) = list_whitelist(&app, &admin).await;
	assert_eq!(status, StatusCode::OK);
	assert!(list_body.contains("new@example.com"));
	assert!(!list_body.contains(&token));

	let missing = request(
		"POST",
		"/api/v1/auth/register",
		Some(r#"{"email":"new@example.com","password":"hunter2hunter2"}"#),
		None,
	);
	let (status, _, _) = call(&app, missing).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);

	let (status, headers, _) =
		call(&app, register_request("new@example.com", "hunter2hunter2", &token, Some("New")))
			.await;
	assert_eq!(status, StatusCode::OK);
	assert!(!cookie_from(&headers, "jwt_token").is_empty());
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 2);

	let (status, _, body) =
		call(&app, register_request("new@example.com", "otherpassword", &token, None)).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(body, r#"{"error":"invalid credentials"}"#);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 2);

	let (_, list_body) = list_whitelist(&app, &admin).await;
	assert!(!list_body.contains("new@example.com"));
}

#[tokio::test]
async fn invite_is_email_bound_legacy_null_is_refused_and_reinvite_rotates() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let admin = create_admin(&app).await;

	state
		.db
		.execute(
			"INSERT INTO whitelist (email) VALUES (?1)",
			vec![DbValue::Text("legacy@example.com".to_string())],
		)
		.unwrap();

	let arbitrary = "a".repeat(64);
	let (status, _, _) =
		call(&app, register_request("legacy@example.com", "hunter2hunter2", &arbitrary, None))
			.await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);
	let (_, list_body) = list_whitelist(&app, &admin).await;
	assert!(list_body.contains("legacy@example.com"));

	let (status, _, body) = admin_invite(&app, &admin, "bound@example.com").await;
	assert_eq!(status, StatusCode::OK);
	let first = invite_token(&body);

	let (status, _, _) =
		call(&app, register_request("other@example.com", "hunter2hunter2", &first, None)).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);

	let (status, _, body) = admin_invite(&app, &admin, "bound@example.com").await;
	assert_eq!(status, StatusCode::OK);
	let second = invite_token(&body);
	assert_ne!(second, first);

	let (status, _, _) =
		call(&app, register_request("bound@example.com", "hunter2hunter2", &first, None)).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);

	let (status, _, _) =
		call(&app, register_request("bound@example.com", "hunter2hunter2", &second, None)).await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 2);
}

#[tokio::test]
async fn invite_registration_rolls_back_when_the_email_already_exists() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let admin = create_admin(&app).await;

	let (status, _, body) = admin_invite(&app, &admin, "admin@example.com").await;
	assert_eq!(status, StatusCode::OK);
	let token = invite_token(&body);

	let (status, _, _) =
		call(&app, register_request("admin@example.com", "hunter2hunter2", &token, None)).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);

	let (_, list_body) = list_whitelist(&app, &admin).await;
	assert!(list_body.contains("admin@example.com"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_invite_registrations_consume_the_invite_once() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let admin = create_admin(&app).await;

	let (status, _, body) = admin_invite(&app, &admin, "race@example.com").await;
	assert_eq!(status, StatusCode::OK);
	let token = invite_token(&body);

	let first = register_request("race@example.com", "hunter2hunter2", &token, None);
	let second = register_request("race@example.com", "hunter2hunter2", &token, None);
	let ((first_status, _, _), (second_status, _, _)) =
		tokio::join!(call(&app, first), call(&app, second));

	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 2);
	match (first_status, second_status) {
		(StatusCode::OK, StatusCode::UNAUTHORIZED) | (StatusCode::UNAUTHORIZED, StatusCode::OK) => {
		},
		other => panic!("expected one success and one refusal, got {other:?}"),
	}
	let (_, list_body) = list_whitelist(&app, &admin).await;
	assert!(!list_body.contains("race@example.com"));
}

#[tokio::test]
async fn non_admins_cannot_manage_the_whitelist() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let admin = create_admin(&app).await;

	let (status, _, body) = admin_invite(&app, &admin, "user@example.com").await;
	assert_eq!(status, StatusCode::OK);
	let token = invite_token(&body);
	let (status, headers, _) =
		call(&app, register_request("user@example.com", "hunter2hunter2", &token, None)).await;
	assert_eq!(status, StatusCode::OK);
	let user = cookie_from(&headers, "jwt_token");

	let (status, _, _) = admin_invite(&app, &admin, "pending@example.com").await;
	assert_eq!(status, StatusCode::OK);

	let (status, _, _) =
		call(&app, request("GET", "/api/v1/admin/whitelist", None, Some(&user))).await;
	assert_eq!(status, StatusCode::FORBIDDEN);

	let invite_body = json!({ "email": "evil@example.com" }).to_string();
	let (status, _, _) =
		call(&app, request("POST", "/api/v1/admin/whitelist", Some(&invite_body), Some(&user)))
			.await;
	assert_eq!(status, StatusCode::FORBIDDEN);

	let remove_body = json!({ "email": "pending@example.com" }).to_string();
	let (status, _, _) =
		call(&app, request("DELETE", "/api/v1/admin/whitelist", Some(&remove_body), Some(&user)))
			.await;
	assert_eq!(status, StatusCode::FORBIDDEN);

	let (status, list_body) = list_whitelist(&app, &admin).await;
	assert_eq!(status, StatusCode::OK);
	assert!(list_body.contains("pending@example.com"));
	assert!(!list_body.contains("evil@example.com"));
}
