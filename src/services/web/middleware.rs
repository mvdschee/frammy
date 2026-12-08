use crate::{
	Error,
	core::{
		handlers::auth::verify_access_token,
		models::auth::{AccessToken, Claims, Role, User},
	},
	repository::{CacheRepository, Database, DbValue, schemas},
	services::web::{HttpServerState, handlers::auth::JWT_COOKIE, rate_limit},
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
use std::{
	net::{IpAddr, SocketAddr},
	sync::Arc,
};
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
/// their reason (see `error.rs` doc comments); anything else becomes a generic
/// 500 via [`internal_error`].
pub fn map_error(error: Error) -> Response {
	let (status, message) = match &error {
		Error::InvalidCredentials => (StatusCode::UNAUTHORIZED, "invalid credentials".to_string()),
		Error::InvalidToken | Error::Jwt(_) => {
			(StatusCode::UNAUTHORIZED, "invalid or expired token".to_string())
		},
		Error::Auth(reason) => (StatusCode::BAD_REQUEST, reason.clone()),
		Error::Chat(reason) => (StatusCode::BAD_REQUEST, reason.clone()),
		Error::NotFound(reason) => (StatusCode::NOT_FOUND, reason.clone()),
		// The provider's own message, so the user can act on it (rate limit,
		// unknown model, ...) instead of guessing behind a generic 502.
		Error::Provider(reason) => (StatusCode::BAD_GATEWAY, reason.clone()),
		Error::EmailExists => (StatusCode::CONFLICT, "email already exists".to_string()),
		Error::RateLimited => {
			(StatusCode::TOO_MANY_REQUESTS, "too many requests, try again later".to_string())
		},
		other => return internal_error("unmapped error", other),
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
			axum::http::Method::PATCH,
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

impl HttpServerState {
	/// Client IP for rate limiting and the audit log: the socket address,
	/// unless `TRUST_PROXY` is on and a reverse proxy reported the client in
	/// `X-Real-IP` or `X-Forwarded-For` (leftmost). Reported values must parse
	/// as an IP, so garbage never reaches a cache key or a log line.
	pub fn client_ip(&self, headers: &HeaderMap, addr: &SocketAddr) -> String {
		if *self.trust_proxy
			&& let Some(ip) = forwarded_ips(headers).find_map(|ip| ip.trim().parse::<IpAddr>().ok())
		{
			return ip.to_string();
		}
		addr.ip().to_string()
	}
}

/// The addresses a reverse proxy reports, in order of preference.
fn forwarded_ips(headers: &HeaderMap) -> impl Iterator<Item = &str> {
	let real_ip = headers.get("X-Real-IP").into_iter().filter_map(|v| v.to_str().ok());
	let forwarded = headers
		.get("X-Forwarded-For")
		.into_iter()
		.filter_map(|v| v.to_str().ok())
		.flat_map(|v| v.split(','));
	real_ip.chain(forwarded)
}

// --- Auth middleware ---

/// Verifies the `jwt_token` cookie and returns its claims.
fn verify_cookie(state: &HttpServerState, jar: &CookieJar) -> Result<Claims, Response> {
	let Some(token) = jar.get(JWT_COOKIE).map(|c| AccessToken::new(c.value().to_string())) else {
		return Err(auth_failure(StatusCode::UNAUTHORIZED));
	};

	match verify_access_token(&token, &state.jwt_secret) {
		Ok(claims) => Ok(claims),
		Err(Error::InvalidToken | Error::Jwt(_)) => Err(auth_failure(StatusCode::UNAUTHORIZED)),
		Err(other) => Err(internal_error("token verification", &other)),
	}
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
	let claims = verify_cookie(&state, &jar)?;

	let mut req = req;
	req.extensions_mut().insert(claims);

	Ok(next.run(req).await)
}

/// Admin check: the [`current_user`] verification, then the role from the
/// store. Claims carry no role (it would go stale), so the DB is the source
/// of truth. An account that no longer exists is an expired session, not a
/// forbidden one.
pub async fn current_admin(
	State(state): State<HttpServerState>,
	jar: CookieJar,
	req: Request,
	next: Next,
) -> Result<Response, Response> {
	let claims = verify_cookie(&state, &jar)?;

	let role = state
		.db
		.get_record::<User>(schemas::USERS_FIND_BY_ID, vec![DbValue::Text(claims.sub.to_string())])
		.map_err(|e| internal_error("role lookup", &e))?
		.map(|u| u.role);

	match role {
		Some(Role::Admin) => {},
		Some(Role::User) => {
			return Err((StatusCode::FORBIDDEN, error_json("forbidden")).into_response());
		},
		None => return Err(auth_failure(StatusCode::UNAUTHORIZED)),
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
