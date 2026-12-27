use crate::{
	core::{
		handlers::auth as core_auth,
		models::{
			auth::{
				AccessToken, Claims, Email, ForgotPayload, LoginPayload, Name, NamePayload,
				Password, RefreshToken, ResetPayload, ResetToken, SuccessAuthResponse, UserPayload,
				WhitelistEmailPayload,
			},
			config::AllowedOrigins,
		},
	},
	services::web::{
		HttpServerState,
		extractors::AppJson,
		middleware::{error_json, map_error},
	},
};
use axum::{
	Json,
	extract::{ConnectInfo, Extension, State},
	http::{HeaderMap, StatusCode, header},
	response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::net::SocketAddr;
use time::Duration;

pub(crate) const JWT_COOKIE: &str = "jwt_token";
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

// No Debug: the payload carries a live secret. The core handler's `expose()`
// is the only plaintext escape.
#[derive(Serialize)]
pub struct InviteResponse {
	pub invite_token: String,
}

#[derive(Clone, Copy)]
enum CookieSecurity {
	Secure,
	LoopbackInsecure,
}

/// One policy builder for auth cookie setting and clearing. `Secure` follows
/// the validated origin policy: https-only deployments get Secure cookies,
/// while http loopback development origins do not. Clearing reuses the same
/// path/HttpOnly/SameSite/Secure attributes as setting so removals always
/// match.
#[derive(Clone, Copy)]
pub struct CookiePolicy {
	security: CookieSecurity,
}

impl CookiePolicy {
	pub fn from_origins(origins: &AllowedOrigins) -> Self {
		let security = if origins.is_https_only() {
			CookieSecurity::Secure
		} else {
			CookieSecurity::LoopbackInsecure
		};
		Self {
			security,
		}
	}

	fn build(
		&self,
		name: &'static str,
		value: String,
		path: &'static str,
		max_age: Duration,
	) -> Cookie<'static> {
		Cookie::build((name, value))
			.path(path)
			.http_only(true)
			.same_site(SameSite::Strict)
			.secure(matches!(self.security, CookieSecurity::Secure))
			.max_age(max_age)
			.build()
	}

	pub fn set(&self, jar: CookieJar, res: &SuccessAuthResponse) -> CookieJar {
		let access = self.build(
			JWT_COOKIE,
			res.access_token.to_string(),
			JWT_COOKIE_PATH,
			Duration::seconds(core_auth::ACCESS_TOKEN_TTL_SECS as i64),
		);
		let refresh = self.build(
			REFRESH_COOKIE,
			res.refresh_token.to_string(),
			REFRESH_COOKIE_PATH,
			Duration::days(core_auth::REFRESH_TOKEN_TTL_DAYS),
		);
		jar.add(access).add(refresh)
	}

	pub fn clear(&self, jar: CookieJar) -> CookieJar {
		let access = self.build(JWT_COOKIE, String::new(), JWT_COOKIE_PATH, Duration::ZERO);
		let refresh =
			self.build(REFRESH_COOKIE, String::new(), REFRESH_COOKIE_PATH, Duration::ZERO);
		jar.add(access).add(refresh)
	}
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
	AppJson(payload): AppJson<UserPayload>,
) -> Response {
	tracing::debug!("POST /api/v1/auth/register");

	let client_ip = match state.client_ip(&headers, &addr) {
		Ok(ip) => ip,
		Err(e) => return map_error(e),
	};

	match core_auth::register(&state.db, &state.jwt_secret, &client_ip, payload).await {
		Ok(res) => (StatusCode::OK, state.cookie_policy.set(jar, &res)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn login_handler(
	State(state): State<HttpServerState>,
	jar: CookieJar,
	ConnectInfo(addr): ConnectInfo<SocketAddr>,
	headers: HeaderMap,
	AppJson(payload): AppJson<LoginPayload>,
) -> Response {
	tracing::debug!("POST /api/v1/auth/login");

	let client_ip = match state.client_ip(&headers, &addr) {
		Ok(ip) => ip,
		Err(e) => return map_error(e),
	};

	match core_auth::login(
		&state.db,
		&state.jwt_secret,
		&client_ip,
		payload,
		state.setup_token_hash.as_ref(),
	)
	.await
	{
		Ok(res) => (StatusCode::OK, state.cookie_policy.set(jar, &res)).into_response(),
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
		Ok(res) => (StatusCode::OK, state.cookie_policy.set(jar, &res)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn logout_handler(State(state): State<HttpServerState>, jar: CookieJar) -> Response {
	tracing::debug!("POST /api/v1/auth/logout");

	let access_token = jar.get(JWT_COOKIE).map(|c| AccessToken::new(c.value().to_string()));
	let refresh_token = jar.get(REFRESH_COOKIE).map(|c| RefreshToken::new(c.value().to_string()));

	let logout = core_auth::logout(
		&state.db,
		&state.jwt_secret,
		access_token.as_ref(),
		refresh_token.as_ref(),
	)
	.await;

	match logout {
		Ok(()) => (StatusCode::OK, state.cookie_policy.clear(jar)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn forgot_password_handler(
	State(state): State<HttpServerState>,
	AppJson(payload): AppJson<ForgotPayload>,
) -> Response {
	tracing::debug!("POST /api/v1/auth/forgot-password");

	match core_auth::forgot_password(&state.db, &state.cache, &payload.email).await {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn reset_password_handler(
	State(state): State<HttpServerState>,
	AppJson(payload): AppJson<ResetPayload>,
) -> Response {
	tracing::debug!("POST /api/v1/auth/reset-password");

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
	AppJson(payload): AppJson<NamePayload>,
) -> Response {
	tracing::trace!("PATCH /api/v1/auth/me");

	if let Err(e) = core_auth::update_name(&state.db, claims.sub, &payload.name).await {
		return map_error(e);
	}

	me_handler(State(state), Extension(claims)).await
}

// --- First-run state ---

/// `GET /auth/state`: public probe for the frontend's first-run flow — true
/// while no account exists, so the UI can offer creating the admin account.
pub async fn state_handler(State(state): State<HttpServerState>) -> Response {
	tracing::trace!("GET /api/v1/auth/state");

	match core_auth::first_run(&state.db).await {
		Ok(first_run) => Json(json!({ "first_run": first_run })).into_response(),
		Err(e) => map_error(e),
	}
}

// --- Admin: whitelist management ---

pub async fn whitelist_invite_handler(
	State(state): State<HttpServerState>,
	AppJson(payload): AppJson<WhitelistEmailPayload>,
) -> Response {
	tracing::debug!("POST /api/v1/admin/whitelist");

	match core_auth::whitelist_invite(&state.db, &payload.email).await {
		Ok(token) => (
			[(header::CACHE_CONTROL, "no-store".to_string())],
			Json(InviteResponse {
				invite_token: token.expose().to_owned(),
			}),
		)
			.into_response(),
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
	AppJson(payload): AppJson<WhitelistEmailPayload>,
) -> Response {
	tracing::debug!("DELETE /api/v1/admin/whitelist");

	match core_auth::whitelist_remove(&state.db, &payload.email).await {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}
