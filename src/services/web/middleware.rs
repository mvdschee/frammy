//! Middleware: error envelope, security headers, CORS, client IP, auth, and
//! rate limiting.

use crate::{
	Error,
	core::{
		handlers::{artifact::artifacts as core_artifacts, auth::verify_access_token},
		models::{
			artifact::artifacts::{ArtifactId, PreviewToken},
			auth::{AccessToken, Claims, ClientIp, Role, User, UserId},
		},
	},
	repository::{
		cache::CacheRepository,
		db::{Database, DbValue},
		schemas,
	},
	services::web::{HttpServerState, handlers::auth::JWT_COOKIE, rate_limit},
};
use axum::{
	Json, Router,
	extract::{Path, Request, State},
	http::{HeaderMap, HeaderValue, StatusCode},
	middleware::{self, Next},
	response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use serde_json::{Value, json};
use std::{
	collections::HashMap,
	net::{IpAddr, SocketAddr},
	sync::Arc,
};
use tower_http::cors::{AllowOrigin, CorsLayer};

#[cfg(test)]
#[path = "middleware.test.rs"]
mod tests;

// --- Error envelope ---

pub fn error_json(message: &str) -> Json<Value> {
	Json(json!({ "error": message }))
}

/// The envelope with a machine-readable code, for the few failures the
/// client is meant to branch on (e.g. `context_hard_cap` → offer the compact
/// action).
pub fn error_json_with_code(message: &str, code: &str) -> Json<Value> {
	Json(json!({ "error": message, "code": code }))
}

/// Logs the full error server-side, returns the generic 500 envelope. Every
/// 500 path goes through here; DB causes and stack traces never reach the wire.
/// Internal causes are app-owned diagnostics, so their detail stays in the log.
pub fn internal_error(context: &str, error: &dyn std::fmt::Display) -> Response {
	tracing::error!("internal error ({context}): {error}");
	(StatusCode::INTERNAL_SERVER_ERROR, error_json("An internal error occurred.")).into_response()
}

/// The one machine-readable code the chat UI branches on: the client offers
/// the compact action instead of a generic error line.
const CONTEXT_HARD_CAP_CODE: &str = "context_hard_cap";

/// Maps an [`Error`] to a status + generic error envelope. The `error` text
/// never carries the reason: inner messages can contain provider bodies,
/// validation input or other user content, so the client only ever gets
/// generic wording. The one body special case is the machine `code` for the
/// failures the UI branches on (`context_hard_cap`), which decides behavior,
/// not displayed text. Internal variants log their full Display through
/// [`internal_error`]; content-bearing failures log metadata at their source.
pub fn map_error(error: Error) -> Response {
	let (status, message, code) = match &error {
		Error::InvalidCredentials => (StatusCode::UNAUTHORIZED, "invalid credentials", None),
		Error::InvalidToken | Error::Jwt(_) => {
			(StatusCode::UNAUTHORIZED, "invalid or expired token", None)
		},
		Error::Auth(_)
		| Error::Chat(_)
		| Error::Artifact(_)
		| Error::Project(_)
		| Error::Upload(_) => (StatusCode::BAD_REQUEST, "invalid request", None),
		Error::ContextHardCap(_) => {
			tracing::debug!("context hard cap gate hit");
			(
				StatusCode::BAD_REQUEST,
				"context limit reached; compact the conversation first",
				Some(CONTEXT_HARD_CAP_CODE),
			)
		},
		Error::NotFound(_) => (StatusCode::NOT_FOUND, "not found", None),
		Error::Provider(_) => {
			// The provider's message stays out of the response and the log: it
			// is untrusted text that can echo request content. The event itself
			// is still logged without it.
			tracing::warn!("provider request failed");
			(StatusCode::BAD_GATEWAY, "provider request failed", None)
		},
		Error::EmailExists | Error::Conflict(_) => (StatusCode::CONFLICT, "conflict", None),
		Error::RateLimited => {
			(StatusCode::TOO_MANY_REQUESTS, "too many requests, try again later", None)
		},
		Error::Cache(_)
		| Error::FileSystem(_)
		| Error::Io(_)
		| Error::Config(_)
		| Error::Database(_)
		| Error::Unknown
		| Error::Image(_)
		| Error::Env(_)
		| Error::MainLoopClosed
		| Error::LockPoisoned => {
			return internal_error("unmapped error", &error);
		},
	};

	let body = match code {
		Some(code) => error_json_with_code(message, code),
		None => error_json(message),
	};

	(status, body).into_response()
}

// --- Security headers ---

/// Response marker for the artifact preview route: the one frameable route.
/// `security_headers` omits `X-Frame-Options` and sends the preview CSP in
/// place of the app's whenever it sees this extension, so the global middleware
/// never overwrites the preview's framing headers. An extension rather than a
/// request header, so a client can never opt itself into the override.
#[derive(Clone, Copy)]
pub struct PreviewFrame;

/// The SPA's CSP: self-hosted scripts/styles, data: URIs plus blob: object
/// URLs for images (attachment thumbnails), API calls stay on the same origin;
/// unsafe-inline style because some libs inject style tags.
const APP_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
	img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'";

/// Artifact preview CSP (04 designs, v1): generated pages run in an opaque
/// sandbox, cannot call the API or reach the network, and are frameable only
/// by our own origin. `style-src 'unsafe-inline'` covers inline `style=""`
/// attributes and `<style>` blocks; scripts stay external relative files. The
/// `sandbox` directive mirrors the frontend iframe's sandbox attribute so a
/// direct navigation to the preview URL (not only a framed embed) still runs
/// the model-generated page in an opaque origin.
const PREVIEW_CSP: &str = "default-src 'none'; script-src 'self'; \
	style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
	font-src 'self' data: blob:; media-src 'self' data: blob:; connect-src 'none'; \
	form-action 'none'; base-uri 'none'; frame-ancestors 'self'; \
	sandbox allow-scripts allow-forms allow-popups";

/// Adds the security headers to every response. The artifact preview route
/// (marked with [`PreviewFrame`]) is the only exception: it omits
/// `X-Frame-Options` and sends [`PREVIEW_CSP`] so the studio iframe can frame
/// it; every other global header is added to both.
pub async fn security_headers(req: Request, next: Next) -> Response {
	let mut response = next.run(req).await;
	let preview = response.extensions().get::<PreviewFrame>().is_some();
	let headers = response.headers_mut();

	if !preview {
		headers.insert("X-Frame-Options", HeaderValue::from_static("DENY"));
	}
	headers.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
	headers.insert("Referrer-Policy", HeaderValue::from_static("no-referrer"));
	headers.insert(
		"Permissions-Policy",
		HeaderValue::from_static("geolocation=(), camera=(), microphone=()"),
	);
	headers.insert("X-Robots-Tag", HeaderValue::from_static("noindex, nofollow"));
	headers.insert(
		"Content-Security-Policy",
		HeaderValue::from_static(if preview {
			PREVIEW_CSP
		} else {
			APP_CSP
		}),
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
	/// unless `TRUST_PROXY` is on and a reverse proxy reported the client.
	/// See [`trusted_client_ip`] for which reported value is trusted and why.
	pub fn client_ip(&self, headers: &HeaderMap, addr: &SocketAddr) -> ClientIp {
		if *self.trust_proxy
			&& let Some(ip) = trusted_client_ip(headers)
		{
			return ClientIp::from_ip(ip);
		}
		ClientIp::from_ip(addr.ip())
	}
}

/// The client as the trusted reverse proxy reports it, never as the raw
/// request claims it. `CF-Connecting-IP` wins: the edge proxy overwrites it,
/// so a client cannot spoof it. Otherwise the *rightmost* `X-Forwarded-For`
/// entry is taken — the trusted proxy appends the real client IP last, while
/// client-supplied entries sit leftmost. Trusting the leftmost entry would
/// let a client rotate fake header values and bypass the rate limiter's IP
/// key entirely. Values must parse as an IP, so garbage never reaches a
/// cache key or a log line.
fn trusted_client_ip(headers: &HeaderMap) -> Option<IpAddr> {
	headers
		.get("CF-Connecting-IP")
		.and_then(|v| v.to_str().ok())
		.and_then(|v| v.trim().parse::<IpAddr>().ok())
		.or_else(|| {
			headers
				.get_all("X-Forwarded-For")
				.iter()
				.flat_map(|v| v.to_str().ok())
				.flat_map(|v| v.split(','))
				.filter_map(|part| part.trim().parse::<IpAddr>().ok())
				.next_back()
		})
}

// --- Auth middleware ---

/// Verifies the `jwt_token` cookie and returns its claims. Tokens denylisted
/// by logout (their `jti`, see `core::handlers::auth::logout`) are rejected.
fn verify_cookie(state: &HttpServerState, jar: &CookieJar) -> Result<Claims, Response> {
	let Some(token) = jar.get(JWT_COOKIE).map(|c| AccessToken::new(c.value().to_string())) else {
		return Err(auth_failure(StatusCode::UNAUTHORIZED));
	};

	match verify_access_token(&token, &state.jwt_secret) {
		Ok(claims) => match state.cache.get(&format!("deny:{}", claims.jti)) {
			Ok(Some(_)) => Err(auth_failure(StatusCode::UNAUTHORIZED)),
			Ok(None) => Ok(claims),
			Err(other) => Err(internal_error("token denylist lookup", &other)),
		},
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

// --- Preview auth middleware ---

/// The preview caller a handler acts for, resolved by [`preview_auth`].
#[derive(Clone, Copy)]
pub struct PreviewGrant {
	pub user_id: UserId,
}

/// Cache key for one artifact's single live preview token id. A new mint
/// overwrites it (invalidating previous tokens); revoke deletes it.
pub(crate) fn preview_token_cache_key(artifact_id: ArtifactId) -> String {
	format!("preview_token:{artifact_id}")
}

fn preview_auth_failure(error: Error) -> Response {
	let mut response = map_error(error);
	// Keep preview framing/CSP headers on auth rejections too, so the route
	// stays the one frameable exception consistently.
	response.extensions_mut().insert(PreviewFrame);
	response
}

/// Preview check for the preview route group: verifies the path token, checks
/// it is the artifact's current live token id (in the cache), then injects a
/// [`PreviewGrant`]. Rejections keep the preview framing headers.
pub async fn preview_auth(
	State(state): State<HttpServerState>,
	Path(params): Path<HashMap<String, String>>,
	req: Request,
	next: Next,
) -> Result<Response, Response> {
	let artifact_id = params
		.get("id")
		.and_then(|raw| ArtifactId::parse(raw).ok())
		.ok_or_else(|| preview_auth_failure(Error::InvalidToken))?;
	let token =
		params.get("token").cloned().ok_or_else(|| preview_auth_failure(Error::InvalidToken))?;

	let token = PreviewToken::new(token);
	let verified = core_artifacts::verify_preview_token(&token, &state.jwt_secret, artifact_id)
		.map_err(preview_auth_failure)?;
	// Deleted/unknown artifacts stay 404 before the live-token check (missing
	// cache entry would otherwise turn them into a 401).
	core_artifacts::get_artifact(&state.db, verified.user_id, artifact_id)
		.map_err(preview_auth_failure)?;

	let live = state
		.cache
		.get(&preview_token_cache_key(artifact_id))
		.map_err(preview_auth_failure)?
		.ok_or_else(|| preview_auth_failure(Error::InvalidToken))?;
	if live != verified.jti.to_string() {
		return Err(preview_auth_failure(Error::InvalidToken));
	}

	let mut req = req;
	req.extensions_mut().insert(PreviewGrant {
		user_id: verified.user_id,
	});
	Ok(next.run(req).await)
}

/// Wraps the preview route group with [`preview_auth`] and the rate limiter
/// (same ordering as [`protected`]).
pub fn preview_protected(
	router: Router<HttpServerState>,
	state: &HttpServerState,
) -> Router<HttpServerState> {
	rate_limit::enforced(router, state)
		.layer(middleware::from_fn_with_state(state.clone(), preview_auth))
}
