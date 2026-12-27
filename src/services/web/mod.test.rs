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
		data_dir: Arc::new(DataDir::from(SafePath::new(&dir_str).unwrap())),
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
		assets_dir: AssetsDir::from(SafePath::new(&dir_str).unwrap()),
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
