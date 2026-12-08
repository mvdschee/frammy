use crate::{
	Error,
	core::{
		handlers::auth as core_auth,
		models::auth::{
			Claims, Email, Name, Password, RefreshToken, ResetToken, SuccessAuthResponse, User,
			UserPayload,
		},
	},
	repository::{DbValue, schemas},
	services::web::{
		HttpServerState,
		middleware::{client_ip, error_json, map_error},
	},
};
use axum::{
	Json,
	extract::{ConnectInfo, Extension, State},
	http::{HeaderMap, StatusCode},
	response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::net::SocketAddr;
use time::Duration;

const JWT_COOKIE: &str = "jwt_token";
const JWT_COOKIE_PATH: &str = "/";
const REFRESH_COOKIE: &str = "refresh_token";
const REFRESH_COOKIE_PATH: &str = "/api/v1/auth";

// no Debug: an auth response; nothing sensitive, but keep the payload family
// uniform with the request payloads above.
#[derive(Serialize)]
pub struct MeResponse {
	pub email: Email,
	pub name: Option<String>,
	pub role: String,
}

// --- Request payloads ---
//
// Register reuses `UserPayload` from core/models; these stay here until more
// routes need them, then they move to core/models.

// no Debug: the payload contains the plaintext password
#[derive(Clone, Deserialize)]
pub struct LoginPayload {
	pub email: Email,
	pub password: Password,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ForgotPayload {
	pub email: Email,
}

// no Debug: the payload contains the plaintext password
#[derive(Clone, Deserialize)]
pub struct ResetPayload {
	pub token: String,
	pub password: Password,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WhitelistEmailPayload {
	pub email: Email,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NamePayload {
	pub name: Name,
}

/// Sets both auth cookies. `http_only` (no JS access) + `SameSite=Strict`.
/// `Secure` comes from `HttpServerState::cookie_secure` (all-https origins).
fn auth_cookies(jar: CookieJar, res: &SuccessAuthResponse, secure: bool) -> CookieJar {
	let access = Cookie::build((JWT_COOKIE, res.access_token.to_string()))
		.path(JWT_COOKIE_PATH)
		.http_only(true)
		.same_site(SameSite::Strict)
		.secure(secure)
		.max_age(Duration::seconds(15 * 60));

	let refresh = Cookie::build((REFRESH_COOKIE, res.refresh_token.to_string()))
		.path(REFRESH_COOKIE_PATH)
		.http_only(true)
		.same_site(SameSite::Strict)
		.secure(secure)
		.max_age(Duration::seconds(7 * 24 * 60 * 60));

	jar.add(access).add(refresh)
}

// Removal must match the original cookie's path exactly: without an explicit
// path the browser defaults to the request's directory (/api/v1/auth), which
// would leave the path-"/" access cookie alive after logout.
fn cleared_cookies(jar: CookieJar) -> CookieJar {
	let access = Cookie::build((JWT_COOKIE, "")).path(JWT_COOKIE_PATH).max_age(Duration::ZERO);
	let refresh =
		Cookie::build((REFRESH_COOKIE, "")).path(REFRESH_COOKIE_PATH).max_age(Duration::ZERO);

	jar.add(access).add(refresh)
}

// --- Handlers ---
// SECURITY: register/login/refresh/forgot/reset are public by design (the
// whitelist gating lives inside the core handlers, the rate limits in
// services/web/rate_limit.rs); whitelist_* require the admin middleware
// (`current_admin`) at the router.

pub async fn register_handler(
	State(state): State<HttpServerState>,
	jar: CookieJar,
	ConnectInfo(addr): ConnectInfo<SocketAddr>,
	headers: HeaderMap,
	Json(payload): Json<UserPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/auth/register");

	match core_auth::register(&state.db, &state.jwt_secret, &client_ip(&headers, &addr), payload)
		.await
	{
		Ok(res) => (StatusCode::OK, auth_cookies(jar, &res, state.cookie_secure)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn login_handler(
	State(state): State<HttpServerState>,
	jar: CookieJar,
	ConnectInfo(addr): ConnectInfo<SocketAddr>,
	headers: HeaderMap,
	Json(payload): Json<LoginPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/auth/login");

	match core_auth::login(
		&state.db,
		&state.jwt_secret,
		&client_ip(&headers, &addr),
		&payload.email,
		&payload.password,
	)
	.await
	{
		Ok(res) => (StatusCode::OK, auth_cookies(jar, &res, state.cookie_secure)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn refresh_handler(State(state): State<HttpServerState>, jar: CookieJar) -> Response {
	tracing::trace!("POST /api/v1/auth/refresh");

	let Some(cookie) = jar.get(REFRESH_COOKIE) else {
		return (StatusCode::UNAUTHORIZED, error_json("invalid or expired token")).into_response();
	};

	match core_auth::refresh(
		&state.db,
		&state.jwt_secret,
		&RefreshToken::new(cookie.value().to_string()),
	)
	.await
	{
		Ok(res) => (StatusCode::OK, auth_cookies(jar, &res, state.cookie_secure)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn logout_handler(State(state): State<HttpServerState>, jar: CookieJar) -> Response {
	tracing::trace!("POST /api/v1/auth/logout");

	let Some(cookie) = jar.get(REFRESH_COOKIE) else {
		return (StatusCode::OK, cleared_cookies(jar)).into_response();
	};

	match core_auth::logout(&state.db, &RefreshToken::new(cookie.value().to_string())).await {
		Ok(()) => (StatusCode::OK, cleared_cookies(jar)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn forgot_password_handler(
	State(state): State<HttpServerState>,
	Json(payload): Json<ForgotPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/auth/forgot-password");

	match core_auth::forgot_password(&state.db, &state.cache, &payload.email).await {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn reset_password_handler(
	State(state): State<HttpServerState>,
	Json(payload): Json<ResetPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/auth/reset-password");

	match core_auth::reset_password(
		&state.db,
		&state.cache,
		&ResetToken::new(payload.token),
		&payload.password,
	)
	.await
	{
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

// --- Authenticated user info ---

/// `GET /auth/me`: identity for the frontend, which cannot read the httpOnly
/// cookies. The DB is the source of truth for the role (claims carry none).
pub async fn me_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/auth/me");

	match core_auth::me(&state.db, claims.sub).await {
		Ok(user) => Json(MeResponse {
			email: user.email,
			name: user.name.map(|n| n.to_string()),
			role: user.role.to_string(),
		})
		.into_response(),
		Err(e) => map_error(e),
	}
}

/// `PATCH /auth/me`: update the display name of the current user. Responds
/// with the fresh identity, same shape as [`me_handler`].
pub async fn update_me_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Json(payload): Json<NamePayload>,
) -> Response {
	tracing::trace!("PATCH /api/v1/auth/me");

	if let Err(e) = core_auth::update_name(&state.db, claims.sub, &payload.name).await {
		return map_error(e);
	}

	match core_auth::me(&state.db, claims.sub).await {
		Ok(user) => Json(MeResponse {
			email: user.email,
			name: user.name.map(|n| n.to_string()),
			role: user.role.to_string(),
		})
		.into_response(),
		Err(e) => map_error(e),
	}
}

// --- First-run state ---

/// `GET /auth/state`: public probe for the frontend's first-run flow — true
/// while no account exists, so the UI can offer creating the admin account.
pub async fn state_handler(State(state): State<HttpServerState>) -> Response {
	tracing::trace!("GET /api/v1/auth/state");

	match core_auth::first_run(&state.db).await {
		Ok(true) => Json(json!({ "first_run": true })).into_response(),
		Ok(false) => Json(json!({ "first_run": false })).into_response(),
		Err(e) => map_error(e),
	}
}

// --- Admin: whitelist management ---

pub async fn whitelist_invite_handler(
	State(state): State<HttpServerState>,
	Json(payload): Json<WhitelistEmailPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/admin/whitelist");

	match core_auth::whitelist_invite(&state.db, &payload.email).await {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn whitelist_list_handler(State(state): State<HttpServerState>) -> Response {
	tracing::trace!("GET /api/v1/admin/whitelist");

	match core_auth::whitelist_list(&state.db).await {
		Ok(list) => Json(list).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn whitelist_remove_handler(
	State(state): State<HttpServerState>,
	Json(payload): Json<WhitelistEmailPayload>,
) -> Response {
	tracing::trace!("DELETE /api/v1/admin/whitelist");

	match core_auth::whitelist_remove(&state.db, &payload.email).await {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}
