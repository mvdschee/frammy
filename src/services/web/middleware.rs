use crate::{
	Error,
	core::{
		handlers::{
			artifact::artifacts as core_artifacts, auth as core_auth,
			chat::conversations as core_chat,
		},
		models::{
			artifact::artifacts::{ArtifactId, PreviewToken},
			auth::{AccessToken, Claims, ClientIp, Role, User, UserId},
			chat::conversations::ConversationId,
			config::{AllowedOrigins, TrustProxy, normalize_ip},
		},
	},
	repository::db::Database,
	services::web::{HttpServerState, handlers::auth::JWT_COOKIE, rate_limit},
};
use axum::{
	Json, Router,
	extract::{ConnectInfo, Path, Request, State},
	http::{HeaderMap, HeaderValue, Method, StatusCode, header},
	middleware::{self, Next},
	response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use serde_json::{Value, json};
use std::{
	collections::HashMap,
	net::{IpAddr, SocketAddr},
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
		Error::Provider(err) => {
			// Typed safe metadata only: the raw upstream body/diagnostic is
			// never in the error, and the wire gets a stable code plus generic
			// wording.
			tracing::warn!("provider request failed: {}", err.code());
			let status = if matches!(err, crate::ProviderError::Timeout) {
				StatusCode::GATEWAY_TIMEOUT
			} else {
				StatusCode::BAD_GATEWAY
			};
			(status, err.client_message(), Some(err.code()))
		},
		Error::Conflict(_) => (StatusCode::CONFLICT, "conflict", None),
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
		| Error::Task(_)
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
/// attributes and `<style>` blocks, and `script-src` allows inline scripts so
/// chat-shared single-file mockups (no external bundle) still run in the
/// sandbox; `connect-src 'none'` keeps every such page off the network. The
/// one network exception is Google Fonts: `style-src` may load their CSS
/// (fonts.googleapis.com) and `font-src` their font files (fonts.gstatic.com),
/// so designs can use webfonts; nothing else external is reachable. The
/// `sandbox` directive mirrors the frontend iframe's sandbox attribute so a
/// direct navigation to the preview URL (not only a framed embed) still runs
/// the model-generated page in an opaque origin.
const PREVIEW_CSP: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; \
	style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
	img-src 'self' data: blob:; font-src 'self' data: blob: https://fonts.gstatic.com; \
	media-src 'self' data: blob:; connect-src 'none'; \
	form-action 'none'; base-uri 'none'; frame-ancestors 'self'; \
	sandbox allow-scripts allow-forms allow-popups";

/// HSTS is sent only when the deployment's allowed origins are all https,
/// i.e. behind a TLS terminator with an explicit HTTPS deployment policy.
const HSTS_POLICY: &str = "max-age=31536000";

/// Adds the security headers to every response. The artifact preview route
/// (marked with [`PreviewFrame`]) is the only exception: it omits
/// `X-Frame-Options` and sends [`PREVIEW_CSP`] so the studio iframe can frame
/// it; every other global header is added to both.
pub async fn security_headers(
	State(state): State<HttpServerState>,
	req: Request,
	next: Next,
) -> Response {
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
	if state.allowed_origins.is_https_only() {
		headers.insert("Strict-Transport-Security", HeaderValue::from_static(HSTS_POLICY));
	}

	response
}

/// CORS with an origin predicate: allow only normalized origins from config.
/// Cookies are the credential channel, so allow credentials.
pub fn cors_layer(allowed_origins: AllowedOrigins) -> CorsLayer {
	let set: AllowOrigin = AllowOrigin::predicate(move |origin, _| {
		origin.to_str().ok().is_some_and(|value| allowed_origins.allows_header(value))
	});

	CorsLayer::new()
		.allow_origin(set)
		.allow_methods([Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE])
		.allow_headers([header::CONTENT_TYPE, header::ACCEPT, header::AUTHORIZATION])
		.allow_credentials(true)
}

// --- Origin enforcement ---

/// Requires an exact allowlisted `Origin` on every unsafe API request (POST,
/// PUT, PATCH, DELETE, ...). Missing, multiple, malformed, `null`, sibling,
/// scheme or port mismatches are rejected before auth, DB, or body work.
/// Safe methods (GET/HEAD/OPTIONS, which covers CORS preflight) are exempt.
pub async fn require_allowed_origin(
	State(state): State<HttpServerState>,
	req: Request,
	next: Next,
) -> Response {
	if is_safe_method(req.method()) {
		return next.run(req).await;
	}

	let mut values = req.headers().get_all(header::ORIGIN).iter();
	let Some(value) = values.next() else {
		return forbidden_origin();
	};
	if values.next().is_some() {
		return forbidden_origin();
	}
	let Ok(raw) = value.to_str() else {
		return forbidden_origin();
	};
	if !state.allowed_origins.allows_header(raw) {
		return forbidden_origin();
	}

	next.run(req).await
}

fn is_safe_method(method: &Method) -> bool {
	method == Method::GET || method == Method::HEAD || method == Method::OPTIONS
}

fn forbidden_origin() -> Response {
	(StatusCode::FORBIDDEN, error_json("forbidden")).into_response()
}

/// Wraps a router group with [`require_allowed_origin`].
pub fn origin_required(
	router: Router<HttpServerState>,
	state: &HttpServerState,
) -> Router<HttpServerState> {
	router.layer(middleware::from_fn_with_state(state.clone(), require_allowed_origin))
}

// --- Client IP ---

impl HttpServerState {
	/// Client IP for rate limiting and the audit log: the socket address,
	/// unless `TRUST_PROXY` trusts the proxy peer to report the client.
	/// Missing peer information or malformed trusted-proxy headers fail
	/// closed instead of collapsing callers into a shared `0.0.0.0` bucket.
	pub fn client_ip(&self, headers: &HeaderMap, addr: &SocketAddr) -> crate::Result<ClientIp> {
		let ip = resolve_client_ip(&self.trust_proxy, headers, addr.ip())?;
		Ok(ClientIp::from_ip(ip))
	}
}

/// The [`HttpServerState::client_ip`] for a whole request: `ConnectInfo` is
/// inserted by `into_make_service_with_connect_info`; its absence is an
/// internal deployment error, not a shared bucket.
pub(crate) fn request_client_ip(state: &HttpServerState, req: &Request) -> crate::Result<ClientIp> {
	let addr = req
		.extensions()
		.get::<ConnectInfo<SocketAddr>>()
		.map(|connect| connect.0)
		.ok_or_else(|| Error::Config("missing peer address for request".to_string()))?;
	state.client_ip(req.headers(), &addr)
}

/// Maximum `X-Forwarded-For` entries accepted before the header is treated as
/// malformed.
const MAX_XFF_ENTRIES: usize = 64;

/// Resolves the client IP under `TRUST_PROXY`. `off` ignores forwarding
/// headers; `cf` trusts `CF-Connecting-IP`; `x-forwarded-for` trusts the
/// rightmost `X-Forwarded-For` entry. The selected header being missing,
/// repeated, empty, or malformed fails closed.
pub(crate) fn resolve_client_ip(
	trust_proxy: &TrustProxy,
	headers: &HeaderMap,
	peer: IpAddr,
) -> crate::Result<IpAddr> {
	match trust_proxy {
		TrustProxy::Off => Ok(normalize_ip(peer)),
		TrustProxy::Cf => {
			let mut values = headers.get_all("CF-Connecting-IP").iter();
			let Some(value) = values.next() else {
				return Err(Error::Config("CF-Connecting-IP header missing".to_string()));
			};
			if values.next().is_some() {
				return Err(Error::Config("multiple CF-Connecting-IP headers".to_string()));
			}
			let raw = value.to_str().map_err(|_| {
				Error::Config("CF-Connecting-IP header is not valid text".to_string())
			})?;
			let ip = raw.trim().parse::<IpAddr>().map_err(|_| {
				Error::Config("CF-Connecting-IP header is not a valid IP address".to_string())
			})?;
			Ok(normalize_ip(ip))
		},
		TrustProxy::XForwardedFor => {
			let mut entries = Vec::new();
			for value in headers.get_all("X-Forwarded-For").iter() {
				let raw = value.to_str().map_err(|_| {
					Error::Config("X-Forwarded-For header is not valid text".to_string())
				})?;
				for part in raw.split(',') {
					let part = part.trim();
					if part.is_empty() {
						return Err(Error::Config(
							"X-Forwarded-For contains an empty entry".to_string(),
						));
					}
					if entries.len() >= MAX_XFF_ENTRIES {
						return Err(Error::Config("X-Forwarded-For chain is too long".to_string()));
					}
					let ip = part.parse::<IpAddr>().map_err(|_| {
						Error::Config("X-Forwarded-For contains an invalid IP address".to_string())
					})?;
					entries.push(ip);
				}
			}
			let Some(ip) = entries.last().copied() else {
				return Err(Error::Config("X-Forwarded-For header missing".to_string()));
			};
			Ok(normalize_ip(ip))
		},
	}
}

// --- Auth middleware ---

/// Verifies the `jwt_token` cookie against the live session allowlist:
/// signature and claims, the session row's existence/ownership/expiry, the
/// user's existence, and the current session version.
fn verify_cookie(state: &HttpServerState, jar: &CookieJar) -> Result<(Claims, User), Response> {
	let Some(token) = jar.get(JWT_COOKIE).map(|c| AccessToken::new(c.value().to_string())) else {
		return Err(auth_failure(StatusCode::UNAUTHORIZED));
	};

	match core_auth::verify_session(&state.db, &token, &state.jwt_secret) {
		Ok(session) => Ok(session),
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
	let (claims, _) = verify_cookie(&state, &jar)?;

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
	let (claims, user) = verify_cookie(&state, &jar)?;

	match user.role {
		Role::Admin => {},
		Role::User => {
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

/// Cache key for one conversation's single live workspace preview token id,
/// same lifecycle as the artifact key. The `conv:` segment keeps the two key
/// spaces apart (ids are plain uuids in both).
pub(crate) fn workspace_preview_token_cache_key(conversation_id: ConversationId) -> String {
	format!("preview_token:conv:{conversation_id}")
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
	let verified =
		core_artifacts::verify_preview_session(&state.db, &token, &state.jwt_secret, artifact_id)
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

/// Workspace preview check for the conversation preview route group: verifies
/// the path token, checks it is the conversation's current live token id (in
/// the cache), then injects a [`PreviewGrant`]. Parallel to [`preview_auth`];
/// the separate token audience keeps the two kinds non-interchangeable.
/// Rejections keep the preview framing headers.
pub async fn workspace_preview_auth(
	State(state): State<HttpServerState>,
	Path(params): Path<HashMap<String, String>>,
	req: Request,
	next: Next,
) -> Result<Response, Response> {
	let conversation_id = params
		.get("id")
		.and_then(|raw| ConversationId::parse(raw).ok())
		.ok_or_else(|| preview_auth_failure(Error::InvalidToken))?;
	let token =
		params.get("token").cloned().ok_or_else(|| preview_auth_failure(Error::InvalidToken))?;

	let token = PreviewToken::new(token);
	let verified = core_chat::verify_workspace_preview_session(
		&state.db,
		&token,
		&state.jwt_secret,
		conversation_id,
	)
	.map_err(preview_auth_failure)?;
	// Deleted/unknown conversations stay 404 before the live-token check
	// (missing cache entry would otherwise turn them into a 401).
	core_chat::load_owned_conversation(&state.db, verified.user_id, conversation_id)
		.map_err(preview_auth_failure)?;

	let live = state
		.cache
		.get(&workspace_preview_token_cache_key(conversation_id))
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

/// Wraps the workspace preview route group with [`workspace_preview_auth`]
/// and the rate limiter (same ordering as [`protected`]).
pub fn workspace_preview_protected(
	router: Router<HttpServerState>,
	state: &HttpServerState,
) -> Router<HttpServerState> {
	rate_limit::enforced(router, state)
		.layer(middleware::from_fn_with_state(state.clone(), workspace_preview_auth))
}

/// Marks a response as coming from a frameable preview route (see
/// [`PreviewFrame`]).
pub(crate) fn preview_response(mut response: Response) -> Response {
	response.extensions_mut().insert(PreviewFrame);
	response
}
