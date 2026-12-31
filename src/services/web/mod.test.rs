// Route-level regression tests for the pentest remediation: JSON body
// rejections must never leak serde internals (CWE-209), and the public login
// limiter must fire at its configured threshold with a Retry-After hint.
use crate::{
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{chat::stream_hub::StreamRegistry, settings::instance_settings, usage},
		models::{
			auth::{JwtSecret, TokenHash, User, UserId},
			chat::conversations::ConversationId,
			config::{AllowedOrigins, AssetsDir, DataDir, LocalModelsUrl, TrustProxy},
			filesystem::SafePath,
			providers::keys::ProviderId,
			settings::{AllowedModel, InstanceSettings},
			usage::{CompletionRate, PricingPayload, PromptRate},
		},
	},
	repository::{
		cache::CacheRepository,
		db::{Database, DbValue},
		schemas,
	},
	services::{
		providers::{ModelInfo, ModelPricing},
		web::{
			HttpServerState, handlers::auth::CookiePolicy, middleware::security_headers,
			rate_limit::RateLimitStore, routes,
		},
	},
	utils::{TestDir, seed_openrouter_settings},
};
use axum::{
	Router,
	body::{Body, to_bytes},
	http::{HeaderMap, Request, StatusCode},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
	io::{BufRead, BufReader, Write},
	net::TcpListener,
	sync::Arc,
	time::Duration,
};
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
	test_state_with(trust_proxy, TEST_ORIGIN)
}

pub fn test_state_with(trust_proxy: bool, origins: &str) -> (HttpServerState, TestDir) {
	let root = TestDir::named(&format!("frammy-web-test-{}", Uuid::new_v4())).unwrap();
	let data_path = root.child("data").unwrap();
	let assets_path = root.child("assets").unwrap();
	let dir_str = data_path.to_string_lossy().into_owned();
	let assets_str = assets_path.to_string_lossy().into_owned();

	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}")).unwrap(),
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}")).unwrap(),
	)
	.unwrap();

	let allowed_origins = AllowedOrigins::try_new(origins).unwrap();
	let cookie_policy = CookiePolicy::from_origins(&allowed_origins);
	let trust_proxy = if trust_proxy {
		TrustProxy::try_new("x-forwarded-for").unwrap()
	} else {
		TrustProxy::try_new("off").unwrap()
	};

	let state = HttpServerState {
		db: Arc::new(db),
		cache: Arc::new(CacheRepository::new()),
		data_dir: Arc::new(DataDir::try_new(&dir_str).unwrap()),
		jwt_secret: JwtSecret::try_new("t".repeat(64)).unwrap(),
		setup_token_hash: Some(test_setup_hash()),
		allowed_origins,
		cookie_policy,
		trust_proxy,
		rate_limits: Arc::new(RateLimitStore::new()),
		assets_dir: AssetsDir::try_new(&assets_str).unwrap(),
		local_models_url: None,
		limits: Arc::new(crate::core::models::config::StorageLimits::defaults()),
		streams: Arc::new(StreamRegistry::default()),
	};
	(state, root)
}

fn app(state: &HttpServerState) -> Router {
	routes::router(state).unwrap().with_state(state.clone())
}

/// POST /api/v1/auth/login with an arbitrary body; oneshot requests carry no
/// ConnectInfo normally (that is `into_make_service_with_connect_info`'s
/// job), so it is injected here — all calls share one IP in the limiter.
pub const TEST_ORIGIN: &str = "http://localhost:3000";

fn connect_info() -> axum::extract::ConnectInfo<std::net::SocketAddr> {
	axum::extract::ConnectInfo("10.0.0.1:50000".parse::<std::net::SocketAddr>().unwrap())
}

fn login(body: &str, content_type: Option<&str>) -> Request<Body> {
	let mut builder = Request::builder()
		.method("POST")
		.uri("/api/v1/auth/login")
		.header("origin", TEST_ORIGIN)
		.extension(connect_info());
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
		.extension(connect_info())
		.body(Body::empty())
		.unwrap()
}

fn post_logout(jwt_cookie: &str, refresh_cookie: &str) -> Request<Body> {
	Request::builder()
		.method("POST")
		.uri("/api/v1/auth/logout")
		.header("origin", TEST_ORIGIN)
		.header("cookie", format!("{jwt_cookie}; {refresh_cookie}"))
		.extension(connect_info())
		.body(Body::empty())
		.unwrap()
}

fn request(method: &str, uri: &str, body: Option<&str>, cookie: Option<&str>) -> Request<Body> {
	let mut builder = Request::builder().method(method).uri(uri).extension(connect_info());
	if method != "GET" {
		builder = builder.header("origin", TEST_ORIGIN);
	}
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

/// Logout must revoke the session server-side (CWE-613): deleting its
/// allowlist row removes the refresh tokens and makes replayed `jwt_token`
/// cookies 401 immediately instead of living out their TTL.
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

	// The other session keeps working: logout deletes one session row, not
	// the account's other logins.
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

	let state_probe = Request::builder()
		.method("GET")
		.uri("/api/v1/auth/state")
		.extension(connect_info())
		.body(Body::empty())
		.unwrap();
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
async fn expired_invites_cannot_register() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let admin = create_admin(&app).await;

	let (status, _, body) = admin_invite(&app, &admin, "late@example.com").await;
	assert_eq!(status, StatusCode::OK);
	let token = invite_token(&body);

	state
		.db
		.execute(
			"UPDATE whitelist SET expires_at = ?2 WHERE email = ?1",
			vec![
				DbValue::Text("late@example.com".to_string()),
				DbValue::Text("2020-01-01T00:00:00+00:00".to_string()),
			],
		)
		.unwrap();

	let (status, _, _) =
		call(&app, register_request("late@example.com", "hunter2hunter2", &token, None)).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);
}

#[tokio::test]
async fn static_fallback_is_rate_limited_per_ip() {
	let (state, _dir) = test_state(false);
	crate::utils::write_test_file(
		state.assets_dir.as_ref().as_str(),
		"index.html",
		b"<h1>index</h1>",
	)
	.unwrap();
	let app = app(&state);
	let static_request = || {
		Request::builder()
			.method("GET")
			.uri("/")
			.extension(connect_info())
			.body(Body::empty())
			.unwrap()
	};

	let (status, _, body) = call(&app, static_request()).await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(body, "<h1>index</h1>");

	// The first request counted once at the Asset tier (100/min); fill the rest
	// of that per-IP bucket and the next request gets 429 with Retry-After.
	for _ in 0..100 {
		state.rate_limits.hit("static:ip:10.0.0.1", 60).unwrap();
	}
	let (status, headers, body) = call(&app, static_request()).await;
	assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
	assert_eq!(body, RATE_LIMITED_BODY);
	assert!(headers.contains_key("Retry-After"));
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

fn login_with_origin(body: &str, origins: &[&str]) -> Request<Body> {
	let mut builder = Request::builder()
		.method("POST")
		.uri("/api/v1/auth/login")
		.header("content-type", "application/json")
		.extension(connect_info());
	for origin in origins {
		builder = builder.header("origin", *origin);
	}
	builder.body(Body::from(body.to_owned())).unwrap()
}

const SETUP_LOGIN_BODY: &str = concat!(
	r#"{"email":"admin@example.com","password":"hunter2hunter2","setup_token":""#,
	"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
	r#""}"#
);

#[tokio::test]
async fn unsafe_requests_require_an_exact_allowed_origin_before_auth_or_db() {
	let (state, _dir) = test_state(false);
	let app = app(&state);

	// valid setup login without Origin must be rejected before the account is
	// created
	let (status, _, _) = call(&app, login_with_origin(SETUP_LOGIN_BODY, &[])).await;
	assert_eq!(status, StatusCode::FORBIDDEN);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 0);

	let bad_origins: &[&[&str]] = &[
		&["null"],
		&["not an origin"],
		&["http://localhost:3001"],
		&["https://localhost:3000"],
		&["http://localhost:3000/extra"],
		&["http://localhost:3000", "http://localhost:3000"],
		&["http://localhost:3000", "http://localhost:3001"],
	];
	for origins in bad_origins {
		let (status, _, _) = call(&app, login_with_origin(SETUP_LOGIN_BODY, origins)).await;
		assert_eq!(status, StatusCode::FORBIDDEN, "origins {origins:?}");
		assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 0);
	}

	// protected mutations also fail the Origin check before auth
	let no_origin = Request::builder()
		.method("POST")
		.uri("/api/v1/artifacts")
		.header("content-type", "application/json")
		.extension(connect_info())
		.body(Body::from(r#"{"title":"x","kind":"design"}"#))
		.unwrap();
	let (status, _, _) = call(&app, no_origin).await;
	assert_eq!(status, StatusCode::FORBIDDEN);

	let with_origin = Request::builder()
		.method("POST")
		.uri("/api/v1/artifacts")
		.header("origin", TEST_ORIGIN)
		.header("content-type", "application/json")
		.extension(connect_info())
		.body(Body::from(r#"{"title":"x","kind":"design"}"#))
		.unwrap();
	let (status, _, _) = call(&app, with_origin).await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);

	// the exact allowed origin proceeds through setup
	let (status, _, _) = call(&app, login_with_origin(SETUP_LOGIN_BODY, &[TEST_ORIGIN])).await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(state.db.count(schemas::USERS_COUNT, &[]).unwrap(), 1);
}

#[tokio::test]
async fn safe_requests_and_cors_preflight_are_exempt_from_origin_requirement() {
	let (state, _dir) = test_state(false);
	let app = app(&state);

	let state_probe = Request::builder()
		.method("GET")
		.uri("/api/v1/auth/state")
		.extension(connect_info())
		.body(Body::empty())
		.unwrap();
	let (status, _, _) = call(&app, state_probe).await;
	assert_eq!(status, StatusCode::OK);

	let preflight = Request::builder()
		.method("OPTIONS")
		.uri("/api/v1/auth/login")
		.header("access-control-request-method", "POST")
		.extension(connect_info())
		.body(Body::empty())
		.unwrap();
	let (status, _, _) = call(&app, preflight).await;
	assert_ne!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn missing_peer_information_fails_closed_instead_of_sharing_a_bucket() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let req =
		Request::builder().method("GET").uri("/api/v1/auth/state").body(Body::empty()).unwrap();
	let (status, _, _) = call(&app, req).await;
	assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn outer_ip_limiter_runs_before_token_verification() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	for _ in 0..300 {
		let _ = state.rate_limits.hit("outer:ip:10.0.0.1", 60).unwrap();
	}
	// An invalid token would be 401 after verification; the outer IP limiter
	// rejects first with 429.
	let (status, headers, body) = call(&app, get_me("jwt_token=not-a-real-token")).await;
	assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
	assert_eq!(body, RATE_LIMITED_BODY);
	assert!(headers.contains_key("Retry-After"));
}

fn cookie_attributes(response_headers: &HeaderMap, name: &str) -> HeaderMap {
	let value = response_headers
		.get_all("set-cookie")
		.iter()
		.filter_map(|v| v.to_str().ok())
		.find(|v| v.starts_with(name))
		.expect("cookie header");
	let mut map = HeaderMap::new();
	for part in value.split(';') {
		let part = part.trim();
		let key = part.split('=').next().unwrap_or("").to_ascii_lowercase();
		if let Ok(header_name) = axum::http::HeaderName::from_bytes(key.as_bytes()) {
			map.insert(header_name, axum::http::HeaderValue::from_str(part).unwrap());
		}
	}
	map
}

#[tokio::test]
async fn loopback_development_uses_insecure_cookies_and_no_hsts() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let (status, headers, _) = call(&app, login(SETUP_LOGIN_BODY, Some("application/json"))).await;
	assert_eq!(status, StatusCode::OK);
	let access = cookie_attributes(&headers, "jwt_token=");
	assert!(!access.contains_key("secure"));
	assert!(access.contains_key("httponly"));
	assert!(access.contains_key("samesite"));
	assert_eq!(access.get("samesite").and_then(|v| v.to_str().ok()), Some("SameSite=Strict"));

	let jwt = cookie_from(&headers, "jwt_token");
	let refresh = cookie_from(&headers, "refresh_token");
	let (status, headers, _) = call(&app, post_logout(&jwt, &refresh)).await;
	assert_eq!(status, StatusCode::OK);
	let cleared_access = cookie_attributes(&headers, "jwt_token=");
	assert!(cleared_access.contains_key("httponly"));
	assert_eq!(
		cleared_access.get("samesite").and_then(|v| v.to_str().ok()),
		Some("SameSite=Strict")
	);
	assert_eq!(cleared_access.get("path").and_then(|v| v.to_str().ok()), Some("Path=/"));
	assert!(!cleared_access.contains_key("secure"));

	let with_headers = app_with_security_headers(&state);
	let (status, headers, _) = call(
		&with_headers,
		Request::builder()
			.method("GET")
			.uri("/api/v1/auth/state")
			.extension(connect_info())
			.body(Body::empty())
			.unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	assert!(!headers.contains_key("strict-transport-security"));
}

#[tokio::test]
async fn https_deployments_get_secure_cookies_and_hsts() {
	let origin = "https://frammy.example.com";
	let (state, _dir) = test_state_with(false, origin);
	let app = app(&state);
	let (status, headers, _) = call(&app, login_with_origin(SETUP_LOGIN_BODY, &[origin])).await;
	assert_eq!(status, StatusCode::OK);
	let access = cookie_attributes(&headers, "jwt_token=");
	assert!(access.contains_key("secure"));
	assert!(access.contains_key("httponly"));
	assert_eq!(access.get("samesite").and_then(|v| v.to_str().ok()), Some("SameSite=Strict"));

	let jwt = cookie_from(&headers, "jwt_token");
	let refresh = cookie_from(&headers, "refresh_token");
	let logout = Request::builder()
		.method("POST")
		.uri("/api/v1/auth/logout")
		.header("origin", origin)
		.header("cookie", format!("{jwt}; {refresh}"))
		.extension(connect_info())
		.body(Body::empty())
		.unwrap();
	let (status, headers, _) = call(&app, logout).await;
	assert_eq!(status, StatusCode::OK);
	let cleared_access = cookie_attributes(&headers, "jwt_token=");
	assert!(cleared_access.contains_key("secure"));
	assert_eq!(
		cleared_access.get("samesite").and_then(|v| v.to_str().ok()),
		Some("SameSite=Strict")
	);

	let with_headers = app_with_security_headers(&state);
	let (status, headers, _) = call(
		&with_headers,
		Request::builder()
			.method("GET")
			.uri("/api/v1/auth/state")
			.extension(connect_info())
			.body(Body::empty())
			.unwrap(),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(
		headers.get("strict-transport-security").and_then(|v| v.to_str().ok()),
		Some("max-age=31536000")
	);
}

fn app_with_security_headers(state: &HttpServerState) -> Router {
	routes::router(state)
		.unwrap()
		.layer(axum::middleware::from_fn_with_state(state.clone(), security_headers))
		.with_state(state.clone())
}

#[test]
fn router_rejects_an_asset_root_overlapping_the_data_dir() {
	let (mut state, _root) = test_state(false);
	state.assets_dir = AssetsDir::try_new(state.data_dir.as_ref().as_str()).unwrap();
	assert!(routes::router(&state).is_err());
}

#[tokio::test]
async fn oversized_json_bodies_are_rejected_by_the_explicit_limit() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let huge = "x".repeat(routes::JSON_BODY_LIMIT + 1);
	let body = format!(r#"{{"email":"{huge}","password":"hunter2hunter2"}}"#);
	let (status, _, response) = call(&app, login(&body, Some("application/json"))).await;
	assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
	assert_eq!(response, GENERIC_BODY);
}

#[tokio::test]
async fn memory_import_has_its_own_body_limit_and_rejects_oversized_batches() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let admin = create_admin(&app).await;

	let huge = "x".repeat(routes::MEMORY_IMPORT_BODY_LIMIT + 1);
	let body = json!({ "files": [{ "path": "a.md", "content": huge }] }).to_string();
	let (status, _, response) =
		call(&app, request("POST", "/api/v1/user/memories/import", Some(&body), Some(&admin)))
			.await;
	assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
	assert_eq!(response, GENERIC_BODY);

	// under the body cap but over the aggregate memory-tree byte cap: the
	// typed payload rejects it before any file is written.
	let chunk = "x".repeat(64 * 1024);
	let body = json!({
		"files": [
			{"path": "a.md", "content": chunk},
			{"path": "b.md", "content": chunk},
			{"path": "c.md", "content": chunk},
			{"path": "d.md", "content": chunk},
			{"path": "e.md", "content": chunk},
		]
	})
	.to_string();
	let (status, _, response) =
		call(&app, request("POST", "/api/v1/user/memories/import", Some(&body), Some(&admin)))
			.await;
	assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
	assert_eq!(response, GENERIC_BODY);
}

fn multipart_request(
	uri: &str,
	cookie: &str,
	boundary: &str,
	parts: &[(&str, &str, &[u8])],
) -> Request<Body> {
	let mut body = Vec::new();
	for (name, filename, bytes) in parts {
		body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
		body.extend_from_slice(
			format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n")
				.as_bytes(),
		);
		body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
		body.extend_from_slice(bytes);
		body.extend_from_slice(b"\r\n");
	}
	body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
	Request::builder()
		.method("POST")
		.uri(uri)
		.header("origin", TEST_ORIGIN)
		.header("content-type", format!("multipart/form-data; boundary={boundary}"))
		.header("cookie", cookie)
		.extension(connect_info())
		.body(Body::from(body))
		.unwrap()
}

#[tokio::test]
async fn upload_routes_override_the_json_body_limit_and_accept_one_file() {
	let (state, _dir) = test_state(false);
	seed_openrouter_settings(&state.db).unwrap();
	let app = app(&state);
	let admin = create_admin(&app).await;

	let (status, _, body) = call(
		&app,
		request(
			"POST",
			"/api/v1/conversations",
			Some(r#"{"provider":"openrouter","model":"openai/gpt-4o-mini"}"#),
			Some(&admin),
		),
	)
	.await;
	assert_eq!(status, StatusCode::CREATED);
	let conversation: Value = serde_json::from_str(&body).expect("conversation JSON");
	let id = conversation["id"].as_str().expect("conversation id").to_owned();
	let uri = format!("/api/v1/conversations/{id}/attachments");

	// a body above the JSON cap still fits the explicit upload cap, and the
	// one-file route returns a one-element list
	const {
		assert!(routes::JSON_BODY_LIMIT < 1_100_000);
	}
	let big = vec![b'a'; 1_100_000];
	let (status, _, body) =
		call(&app, multipart_request(&uri, &admin, "testboundary", &[("file", "big.txt", &big)]))
			.await;
	assert_eq!(status, StatusCode::OK, "{body}");
	let uploaded: Value = serde_json::from_str(&body).expect("upload JSON");
	assert_eq!(uploaded.as_array().map(Vec::len), Some(1));

	// two file parts no longer match the client's one-file flow
	let (status, _, _) = call(
		&app,
		multipart_request(
			&uri,
			&admin,
			"testboundary",
			&[("file", "a.txt", b"a"), ("file", "b.txt", b"b")],
		),
	)
	.await;
	assert_eq!(status, StatusCode::BAD_REQUEST);
}

async fn create_regular_user(app: &Router, admin_cookie: &str, email: &str) -> String {
	let (status, _, body) = admin_invite(app, admin_cookie, email).await;
	assert_eq!(status, StatusCode::OK);
	let token = invite_token(&body);
	let (status, headers, _) =
		call(app, register_request(email, "hunter2hunter2", &token, None)).await;
	assert_eq!(status, StatusCode::OK);
	cookie_from(&headers, "jwt_token")
}

/// A tiny OpenAI-compatible mock server that answers `times` requests with
/// the given status line and body (any path). Returns the base URL for the
/// `local` provider (`LOCAL_MODELS_URL`).
fn spawn_json_server(times: usize, status_line: &str, body: String) -> String {
	let listener = TcpListener::bind("127.0.0.1:0").expect("mock binds");
	let addr = listener.local_addr().expect("mock addr");
	let response = format!(
		"{status_line}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
		body.len()
	);
	std::thread::spawn(move || {
		for _ in 0..times {
			let (sock, _) = listener.accept().expect("mock accepts");
			let mut reader = BufReader::new(sock.try_clone().expect("clone"));
			let mut line = String::new();
			loop {
				reader.read_line(&mut line).expect("mock reads header");
				if line.trim().is_empty() {
					break;
				}
				line.clear();
			}
			let mut sock = sock;
			sock.write_all(response.as_bytes()).expect("mock writes");
		}
	});
	format!("http://{addr}/v1")
}

fn state_with_local_url(base_url: &str) -> (HttpServerState, TestDir) {
	let (mut state, dir) = test_state(false);
	state.local_models_url = Some(LocalModelsUrl::try_new(base_url).expect("local url"));
	(state, dir)
}

fn seed_local_provider(state: &HttpServerState) {
	let settings: InstanceSettings = serde_json::from_str(
		r#"{"providers":[{"provider":"local","enabled":true,"zero_retention":true,"models":["mock-a"]}]}"#,
	)
	.expect("settings json");
	instance_settings::update_settings(&state.db, &settings).expect("save settings");
}

#[tokio::test]
async fn non_admin_cannot_refresh_model_pricing() {
	let (state, _dir) = test_state(false);
	let app = app(&state);
	let admin = create_admin(&app).await;
	let user = create_regular_user(&app, &admin, "user@example.com").await;

	let (status, _, _) = call(
		&app,
		request("POST", "/api/v1/admin/providers/local/models/refresh", None, Some(&user)),
	)
	.await;
	assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn model_listing_get_leaves_pricing_unchanged_and_refresh_preserves_manual_rates()
-> crate::Result<()> {
	let mock_body = r#"{"data":[{"id":"mock-a","name":"Mock A"}]}"#.to_string();
	let base_url = spawn_json_server(2, "HTTP/1.1 200 OK", mock_body);
	let (state, _dir) = state_with_local_url(&base_url);
	seed_local_provider(&state);

	let local = ProviderId::try_new("local")?;
	let mock = AllowedModel::try_new("mock-a")?;
	let catalog = vec![ModelInfo {
		id: "mock-a".to_string(),
		name: "Mock A".to_string(),
		context_length: None,
		pricing: Some(ModelPricing {
			prompt: 0.5,
			completion: 1.0,
			cache_read: None,
			cache_write: None,
		}),
	}];
	usage::seed_pricing(&state.db, &local, &catalog, std::slice::from_ref(&mock))?;
	let before = usage::list_pricing(&state.db)?;
	assert_eq!(before.len(), 1);
	assert_eq!(before[0].prompt, Some(PromptRate::try_new(0.5)?));
	assert!(!before[0].manual.value());

	let app = app(&state);
	let admin = create_admin(&app).await;

	// The ordinary GET returns the live listing without touching the table.
	let (status, _, body) =
		call(&app, request("GET", "/api/v1/providers/local/models", None, Some(&admin))).await;
	assert_eq!(status, StatusCode::OK);
	assert!(body.contains("mock-a"));
	let after_get = usage::list_pricing(&state.db)?;
	assert_eq!(after_get.len(), 1);
	assert_eq!(after_get[0].prompt, before[0].prompt);
	assert_eq!(after_get[0].updated_at, before[0].updated_at);

	// A manual override survives the explicit admin refresh action.
	usage::set_pricing(
		&state.db,
		&PricingPayload {
			provider: local,
			model: mock,
			prompt: Some(PromptRate::try_new(2.0)?),
			completion: Some(CompletionRate::try_new(3.0)?),
			cache_read: None,
			cache_write: None,
		},
	)?;
	let (status, _, body) = call(
		&app,
		request("POST", "/api/v1/admin/providers/local/models/refresh", None, Some(&admin)),
	)
	.await;
	assert_eq!(status, StatusCode::OK);
	assert!(body.contains("mock-a"));
	let after_refresh = usage::list_pricing(&state.db)?;
	assert_eq!(after_refresh.len(), 1);
	assert!(after_refresh[0].manual.value());
	assert_eq!(after_refresh[0].prompt, Some(PromptRate::try_new(2.0)?));
	assert_eq!(after_refresh[0].completion, Some(CompletionRate::try_new(3.0)?));
	Ok(())
}

#[tokio::test]
async fn provider_errors_on_rest_redact_raw_body_and_carry_a_stable_code() {
	let secret = "sk-synthetic-rest-secret";
	let body = format!("{{\"error\":\"bad key {secret}\"}}");
	let base_url = spawn_json_server(1, "HTTP/1.1 401 Unauthorized", body);
	let (state, _dir) = state_with_local_url(&base_url);
	let app = app(&state);
	let admin = create_admin(&app).await;

	let (status, _, response) =
		call(&app, request("GET", "/api/v1/providers/local/models", None, Some(&admin))).await;
	assert_eq!(status, StatusCode::BAD_GATEWAY);
	assert!(!response.contains(secret), "response leaked the provider body: {response}");
	let value: Value = serde_json::from_str(&response).expect("error JSON");
	assert_eq!(value["code"], "provider_authentication");
	assert_eq!(value["error"], "provider authentication failed");
}

async fn create_conversation_for(app: &Router, cookie: &str) -> String {
	let (status, _, body) = call(
		app,
		request(
			"POST",
			"/api/v1/conversations",
			Some(r#"{"provider":"openrouter","model":"openai/gpt-4o-mini"}"#),
			Some(cookie),
		),
	)
	.await;
	assert_eq!(status, StatusCode::CREATED, "{body}");
	let value: Value = serde_json::from_str(&body).expect("conversation JSON");
	value["id"].as_str().expect("conversation id").to_owned()
}

fn user_id_for(state: &HttpServerState, email: &str) -> UserId {
	state
		.db
		.get_record::<User>(schemas::USERS_FIND_BY_EMAIL, vec![DbValue::Text(email.to_string())])
		.expect("lookup user")
		.expect("user row")
		.id
}

#[tokio::test]
async fn stream_attach_and_stop_check_ownership_before_the_registry() {
	let (state, _dir) = test_state(false);
	seed_openrouter_settings(&state.db).unwrap();
	let app = app(&state);
	let admin = create_admin(&app).await;
	let other = create_regular_user(&app, &admin, "other@example.com").await;
	let conversation = create_conversation_for(&app, &admin).await;
	let unknown = ConversationId::new().to_string();
	let admin_id = user_id_for(&state, "admin@example.com");

	// No run yet: unknown and foreign conversation reads match exactly, and
	// an owned conversation with no active run reads as no active stream.
	let (unknown_status, _, unknown_body) = call(
		&app,
		request("GET", &format!("/api/v1/conversations/{unknown}/stream"), None, Some(&admin)),
	)
	.await;
	let (foreign_status, _, foreign_body) = call(
		&app,
		request("GET", &format!("/api/v1/conversations/{conversation}/stream"), None, Some(&other)),
	)
	.await;
	assert_eq!(unknown_status, StatusCode::NOT_FOUND);
	assert_eq!(foreign_status, StatusCode::NOT_FOUND);
	assert_eq!(unknown_body, foreign_body);
	let (owned_status, _, _) = call(
		&app,
		request("GET", &format!("/api/v1/conversations/{conversation}/stream"), None, Some(&admin)),
	)
	.await;
	assert_eq!(owned_status, StatusCode::NOT_FOUND);

	let (owned_stop, _, _) = call(
		&app,
		request(
			"POST",
			&format!("/api/v1/conversations/{conversation}/stream/stop"),
			None,
			Some(&admin),
		),
	)
	.await;
	assert_eq!(owned_stop, StatusCode::ACCEPTED);

	let (unknown_stop_status, _, unknown_stop_body) = call(
		&app,
		request(
			"POST",
			&format!("/api/v1/conversations/{unknown}/stream/stop"),
			None,
			Some(&admin),
		),
	)
	.await;
	let (foreign_stop_status, _, foreign_stop_body) = call(
		&app,
		request(
			"POST",
			&format!("/api/v1/conversations/{conversation}/stream/stop"),
			None,
			Some(&other),
		),
	)
	.await;
	assert_eq!(unknown_stop_status, StatusCode::NOT_FOUND);
	assert_eq!(foreign_stop_status, StatusCode::NOT_FOUND);
	assert_eq!(unknown_stop_body, foreign_stop_body);

	// With an active run, a foreign stop still reads as not found, never
	// cancels, and a foreign attach reads the same not-found response.
	let conversation_id = ConversationId::parse(&conversation).expect("conversation id");
	let hub = state.streams.start(conversation_id, admin_id, 1).expect("start hub");
	let watcher = Arc::clone(&hub);
	let stopper = tokio::spawn(async move {
		while !watcher.is_cancelled() {
			tokio::time::sleep(Duration::from_millis(1)).await;
		}
		watcher.finish_one();
	});

	let (foreign_attach_status, _, foreign_attach_body) = call(
		&app,
		request("GET", &format!("/api/v1/conversations/{conversation}/stream"), None, Some(&other)),
	)
	.await;
	assert_eq!(foreign_attach_status, StatusCode::NOT_FOUND);
	assert_eq!(foreign_attach_body, unknown_body);

	let (foreign_active_stop_status, _, foreign_active_stop_body) = call(
		&app,
		request(
			"POST",
			&format!("/api/v1/conversations/{conversation}/stream/stop"),
			None,
			Some(&other),
		),
	)
	.await;
	assert_eq!(foreign_active_stop_status, StatusCode::NOT_FOUND);
	assert_eq!(foreign_active_stop_body, unknown_stop_body);
	assert!(!hub.is_cancelled());

	// The owner can stop the active run.
	let (status, _, _) = call(
		&app,
		request(
			"POST",
			&format!("/api/v1/conversations/{conversation}/stream/stop"),
			None,
			Some(&admin),
		),
	)
	.await;
	assert_eq!(status, StatusCode::ACCEPTED);
	stopper.await.expect("stream stopper task");
	assert!(hub.is_cancelled());
	assert!(hub.is_completed());
}

#[tokio::test]
async fn delete_cancels_the_active_run_and_a_second_send_conflicts() {
	let (state, _dir) = test_state(false);
	seed_openrouter_settings(&state.db).unwrap();
	let app = app(&state);
	let admin = create_admin(&app).await;
	let conversation = create_conversation_for(&app, &admin).await;
	let conversation_id = ConversationId::parse(&conversation).expect("conversation id");
	let admin_id = user_id_for(&state, "admin@example.com");

	let hub = state.streams.start(conversation_id, admin_id, 1).expect("start hub");
	let watcher = Arc::clone(&hub);
	let stopper = tokio::spawn(async move {
		while !watcher.is_cancelled() {
			tokio::time::sleep(Duration::from_millis(1)).await;
		}
		watcher.finish_one();
	});

	// A second send while the run is active is refused and writes nothing.
	let (status, _, body) = call(
		&app,
		request(
			"POST",
			&format!("/api/v1/conversations/{conversation}/messages"),
			Some(r#"{"content":"hello"}"#),
			Some(&admin),
		),
	)
	.await;
	assert_eq!(status, StatusCode::CONFLICT, "{body}");
	assert_eq!(
		state
			.db
			.count(
				"SELECT count(*) FROM messages WHERE conversation_id = ?1",
				&[DbValue::Text(conversation.clone())],
			)
			.unwrap(),
		0
	);
	let current = state.streams.get(conversation_id, admin_id).expect("active hub");
	assert!(Arc::ptr_eq(&hub, &current), "the active run must not be replaced");

	// Delete cancels the active run and soft-deletes the conversation.
	let (status, _, body) = call(
		&app,
		request("DELETE", &format!("/api/v1/conversations/{conversation}"), None, Some(&admin)),
	)
	.await;
	assert_eq!(status, StatusCode::OK, "{body}");
	stopper.await.expect("stream stopper task");
	assert!(hub.is_cancelled());
	assert!(hub.is_completed());
	assert_eq!(
		state
			.db
			.count(
				"SELECT count(*) FROM conversations WHERE id = ?1 AND deleted_at IS NOT NULL",
				&[DbValue::Text(conversation.clone())],
			)
			.unwrap(),
		1
	);
	assert!(!state.streams.has_active(conversation_id));
}

#[tokio::test]
async fn verification_scrubs_provider_body_and_stored_detail() -> crate::Result<()> {
	let secret = "sk-synthetic-verify-secret";
	let body = format!("{{\"error\":\"bad key {secret}\"}}");
	let base_url = spawn_json_server(1, "HTTP/1.1 401 Unauthorized", body);
	let (state, _dir) = state_with_local_url(&base_url);
	seed_local_provider(&state);
	let app = app(&state);
	let admin = create_admin(&app).await;

	let (status, _, response) = call(
		&app,
		request(
			"POST",
			"/api/v1/admin/providers/local/verify",
			Some(r#"{"models":["mock-a"]}"#),
			Some(&admin),
		),
	)
	.await;
	assert_eq!(status, StatusCode::OK, "{response}");
	assert!(!response.contains(secret), "verification response leaked: {response}");
	let value: Value = serde_json::from_str(&response).expect("verification JSON");
	assert_eq!(value[0]["status"], "error");
	assert_eq!(value[0]["detail"], "provider authentication failed");

	let (status, _, stored_response) =
		call(&app, request("GET", "/api/v1/admin/providers/local/verify", None, Some(&admin)))
			.await;
	assert_eq!(status, StatusCode::OK);
	assert!(!stored_response.contains(secret));
	assert_eq!(
		state.db.count(
			"SELECT count(*) FROM model_verifications WHERE detail LIKE ?1",
			&[DbValue::Text(format!("%{secret}%"))],
		)?,
		0
	);
	assert_eq!(
		state.db.count(
			"SELECT count(*) FROM model_verifications WHERE detail = ?1",
			&[DbValue::Text("provider authentication failed".to_string())],
		)?,
		1
	);
	Ok(())
}
