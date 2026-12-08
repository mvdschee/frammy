use crate::{
	Error,
	core::{
		handlers::auth::verify_access_token,
		models::auth::{AccessToken, Claims, Role, User},
	},
	repository::{CacheRepository, Database, DbValue, schemas},
	services::web::{HttpServerState, rate_limit},
};
use axum::{
	Json, Router,
	extract::{Request, State},
	http::{HeaderMap, HeaderValue, StatusCode},
	middleware::{self, Next},
	response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};
use tower_http::cors::{AllowOrigin, CorsLayer};

// --- Error envelope ---

pub fn error_json(message: &str) -> Json<Value> {
	Json(json!({ "error": message }))
}

/// Logs the full error server-side, returns the generic 500 envelope. Every
/// 500 path goes through here; DB causes and stack traces never reach the wire.
pub fn internal_error(context: &str, error: &dyn std::fmt::Display) -> Response {
	tracing::error!("internal error ({context}): {error}");
	(StatusCode::INTERNAL_SERVER_ERROR, error_json("An internal error occurred.")).into_response()
}

/// Maps an [`Error`] to a status + error envelope. Client-safe variants carry
/// their Display string (see `error.rs` doc comments); anything else becomes a
/// generic 500 via [`internal_error`].
pub fn map_error(error: Error) -> Response {
	let (status, message) = match &error {
		Error::InvalidCredentials => (StatusCode::UNAUTHORIZED, "invalid credentials"),
		Error::InvalidToken | Error::Jwt(_) => {
			(StatusCode::UNAUTHORIZED, "invalid or expired token")
		},
		Error::Auth(_) => (StatusCode::BAD_REQUEST, ""),
		Error::Chat(_) => (StatusCode::BAD_REQUEST, ""),
		Error::NotFound(_) => (StatusCode::NOT_FOUND, ""),
		Error::Provider(_) => (StatusCode::BAD_GATEWAY, "the model provider is unavailable"),
		Error::EmailExists => (StatusCode::CONFLICT, "email already exists"),
		Error::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "too many requests, try again later"),
		other => return internal_error("unmapped error", other),
	};

	let message = if message.is_empty() {
		error.to_string()
	} else {
		message.to_string()
	};
	(status, error_json(&message)).into_response()
}

// --- Security headers ---

/// Adds the security headers to every response.
pub async fn security_headers(req: Request, next: Next) -> Response {
	let mut response = next.run(req).await;

	let headers = response.headers_mut();
	headers.insert("X-Frame-Options", HeaderValue::from_static("DENY"));
	headers.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
	headers.insert("Referrer-Policy", HeaderValue::from_static("no-referrer"));
	headers.insert(
		"Permissions-Policy",
		HeaderValue::from_static("geolocation=(), camera=(), microphone=()"),
	);
	headers.insert("X-Robots-Tag", HeaderValue::from_static("noindex, nofollow"));
	headers.insert(
		"Content-Security-Policy",
		// Same-origin SPA: self-hosted scripts/styles, data: URIs for images,
		// API calls stay on the same origin; unsafe-inline style because some
		// libs inject style tags.
		HeaderValue::from_static(
			"default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
			 img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'",
		),
	);

	response
}

/// CORS with an origin predicate: allow only origins from config. Cookies are
/// the credential channel, so allow credentials.
pub fn cors_layer(allowed_origins: Arc<Vec<String>>) -> CorsLayer {
	let set: AllowOrigin = AllowOrigin::predicate(move |origin, _| {
		allowed_origins.iter().any(|allowed| allowed.as_str() == origin.to_str().unwrap_or(""))
	});

	CorsLayer::new()
		.allow_origin(set)
		.allow_methods([
			axum::http::Method::GET,
			axum::http::Method::POST,
			axum::http::Method::PUT,
			axum::http::Method::DELETE,
		])
		.allow_headers([
			axum::http::header::CONTENT_TYPE,
			axum::http::header::ACCEPT,
			axum::http::header::AUTHORIZATION,
		])
		.allow_credentials(true)
}

// --- Client IP ---

/// Proxy-aware client IP: `X-Real-IP` → `X-Forwarded-For` (leftmost) → the
/// socket address. Handlers get the socket address from `ConnectInfo<SocketAddr>`.
pub fn client_ip(headers: &HeaderMap, addr: &SocketAddr) -> String {
	if let Some(real_ip) = headers.get("X-Real-IP").and_then(|v| v.to_str().ok()) {
		return real_ip.to_string();
	}
	if let Some(forwarded) = headers.get("X-Forwarded-For").and_then(|v| v.to_str().ok())
		&& let Some(leftmost) = forwarded.split(',').next()
	{
		return leftmost.trim().to_string();
	}
	addr.ip().to_string()
}

// --- Auth middleware ---

fn extract_token(jar: &CookieJar) -> Option<AccessToken> {
	jar.get("jwt_token").map(|c| AccessToken::new(c.value().to_string()))
}

fn auth_failure(status: StatusCode) -> Response {
	(status, error_json("invalid or expired token")).into_response()
}

/// Auth check for protected routes: verifies the
/// `jwt_token` cookie and inserts `Claims` into request extensions. Handlers
/// read it with `Extension<Claims>`.
pub async fn current_user(
	State(state): State<HttpServerState>,
	jar: CookieJar,
	req: Request,
	next: Next,
) -> Result<Response, Response> {
	let Some(token) = extract_token(&jar) else {
		return Err(auth_failure(StatusCode::UNAUTHORIZED));
	};

	let claims = match verify_access_token(&token, &state.jwt_secret) {
		Ok(claims) => claims,
		Err(Error::InvalidToken | Error::Jwt(_)) => {
			return Err(auth_failure(StatusCode::UNAUTHORIZED));
		},
		Err(other) => return Err(internal_error("token verification", &other)),
	};

	let mut req = req;
	req.extensions_mut().insert(claims);

	Ok(next.run(req).await)
}

/// Admin check: runs the [`current_user`] verification, then loads the user
/// and verifies the role. Claims carry no role (it would go stale), so the DB
/// is the source of truth.
pub async fn current_admin(
	State(state): State<HttpServerState>,
	jar: CookieJar,
	req: Request,
	next: Next,
) -> Result<Response, Response> {
	let Some(token) = extract_token(&jar) else {
		tracing::trace!("noToken");
		return Err(auth_failure(StatusCode::UNAUTHORIZED));
	};

	let claims = match verify_access_token(&token, &state.jwt_secret) {
		Ok(claims) => claims,
		Err(Error::InvalidToken | Error::Jwt(_)) => {
			tracing::trace!("InvalidToken");
			return Err(auth_failure(StatusCode::UNAUTHORIZED));
		},
		Err(other) => {
			tracing::trace!("OtherTokenIssue");
			return Err(internal_error("token verification", &other));
		},
	};

	let user: Option<User> = state
		.db
		.get_record(schemas::USERS_FIND_BY_ID, vec![DbValue::Text(claims.sub.to_string())])
		.map_err(|e| internal_error("role lookup", &e))?;

	match user.map(|u| u.role) {
		Some(Role::Admin) => {},
		Some(Role::User) | None => {
			return Err((StatusCode::FORBIDDEN, error_json("forbidden")).into_response());
		},
	}

	let mut req = req;
	req.extensions_mut().insert(claims);

	Ok(next.run(req).await)
}

/// Wraps a router group with the [`current_user`] check and the rate
/// limiter: the limiter sits under the auth middleware, so it sees both the
/// matched path and the caller's claims.
pub fn protected(
	router: Router<HttpServerState>,
	state: &HttpServerState,
) -> Router<HttpServerState> {
	rate_limit::enforced(router, state)
		.layer(middleware::from_fn_with_state(state.clone(), current_user))
}

/// Wraps a router group with the [`current_admin`] check and the rate
/// limiter (see [`protected`] for the ordering).
pub fn admin_only(
	router: Router<HttpServerState>,
	state: &HttpServerState,
) -> Router<HttpServerState> {
	rate_limit::enforced(router, state)
		.layer(middleware::from_fn_with_state(state.clone(), current_admin))
}
