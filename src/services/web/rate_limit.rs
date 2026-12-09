// Rate limiting is transport policy, not domain logic: it lives here in the
// web layer and the core handlers stay pure (no cache, no limits). Every
// limited endpoint is listed once in `rule_for`; the `enforce` middleware is
// installed once per route group (`enforced` here + `protected`/`admin_only`
// in middleware.rs) and runs after routing — so it sees the matched path —
// and inside the auth middleware, so it sees the caller's claims.
use crate::{
	Error,
	core::models::auth::Claims,
	services::web::{HttpServerState, middleware::map_error},
};
use axum::{
	extract::{ConnectInfo, MatchedPath, Request, State},
	middleware::Next,
	response::Response,
};
use std::{
	net::{IpAddr, SocketAddr},
	time::Duration,
};

/// Severity-tiered rate-limit presets, one per abuse surface. The comment on
/// each variant names the endpoints that use it and why the preset fits.
pub(crate) enum Limit {
	/// Public credential endpoints (login, register, reset_password): abuse
	/// is brute force or credential stuffing. 5/min.
	Critical,
	/// Public endpoint with zero legitimate volume: forgot_password hands
	/// out no email in v1, so traffic is spam or probing. 3/hour.
	High,
	/// Public endpoint clients call automatically (refresh on access-token
	/// expiry, logout, the first-run probe): must never throttle normal use.
	/// 30/min.
	Medium,
	/// Interactive authenticated writes: chat sends and conversation CRUD.
	/// 20/min.
	Low,
	/// Occasional authenticated writes and admin actions: display name,
	/// provider keys, settings, the live provider model list (an external
	/// call), whitelist management and model verification. 10/min.
	Minimal,
}

impl Limit {
	const fn preset(self) -> (u32, Duration) {
		match self {
			Limit::Critical => (5, Duration::from_secs(60)),
			Limit::High => (3, Duration::from_secs(60 * 60)),
			Limit::Medium => (30, Duration::from_secs(60)),
			Limit::Low => (20, Duration::from_secs(60)),
			Limit::Minimal => (10, Duration::from_secs(60)),
		}
	}
}

/// The rule table: every limited endpoint as (method, path pattern) → level.
/// Paths are matched without the `/api/v1` prefix; endpoints not listed are
/// unlimited.
fn rule_for(method: &str, path: &str) -> Option<Limit> {
	match (method, path) {
		// Public auth surface: credential brute force and stuffing.
		("POST", "/auth/login") | ("POST", "/auth/register") | ("POST", "/auth/reset-password") => {
			Some(Limit::Critical)
		},
		// Public with zero legitimate volume (no email delivery in v1).
		("POST", "/auth/forgot-password") => Some(Limit::High),
		// Public but client-automated (rotation on access-token expiry,
		// leaving the app, the first-run probe on every page load).
		("POST", "/auth/refresh") | ("POST", "/auth/logout") | ("GET", "/auth/state") => {
			Some(Limit::Medium)
		},
		// Occasional authenticated writes and admin actions.
		("PATCH", "/auth/me")
		| ("PUT" | "DELETE", "/providers/{provider}/key")
		| ("PUT", "/settings")
		| ("GET" | "PUT", "/user/settings")
		| ("GET", "/providers/{provider}/models")
		| ("POST" | "DELETE", "/admin/whitelist")
		| ("POST", "/admin/providers/{provider}/verify") => Some(Limit::Minimal),
		// Interactive authenticated writes.
		("POST", "/conversations")
		| ("PATCH" | "DELETE", "/conversations/{id}")
		| ("POST", "/conversations/{id}/messages")
		| ("POST", "/conversations/{id}/attachments") => Some(Limit::Low),
		_ => None,
	}
}

/// Wraps a route group with the [`enforce`] limiter. Applied on the public
/// auth group in routes/mod.rs, and inside `protected`/`admin_only` (under
/// the auth middleware, so claims are visible) for the private groups.
pub fn enforced(
	router: axum::Router<HttpServerState>,
	state: &HttpServerState,
) -> axum::Router<HttpServerState> {
	router.route_layer(axum::middleware::from_fn_with_state(state.clone(), enforce))
}

/// The limiter middleware: looks the endpoint up in `rule_for` and counts
/// one fixed-window hit per caller — the authenticated user when claims are
/// present, the client IP for public routes. Unlisted endpoints pass through.
pub async fn enforce(State(state): State<HttpServerState>, req: Request, next: Next) -> Response {
	let method = req.method().as_str().to_owned();
	let path = req
		.extensions()
		.get::<MatchedPath>()
		.map(|p| p.as_str().trim_start_matches("/api/v1").to_owned());

	let Some(level) = path.as_deref().and_then(|p| rule_for(&method, p)) else {
		return next.run(req).await;
	};

	let identity = match req.extensions().get::<Claims>() {
		Some(claims) => format!("user:{}", claims.sub),
		None => format!("ip:{}", request_ip(&state, &req)),
	};
	let key = format!("limit:{method}:{}:{identity}", path.unwrap_or_default());
	let (limit, window) = level.preset();

	match state.cache.increment(&key, window.as_secs()) {
		Ok(count) if count <= u64::from(limit) => next.run(req).await,
		Ok(_) => map_error(Error::RateLimited),
		Err(e) => map_error(e),
	}
}

/// [`HttpServerState::client_ip`] for a whole request: the socket address
/// comes from the `ConnectInfo` extension, inserted by
/// `into_make_service_with_connect_info`.
fn request_ip(state: &HttpServerState, req: &Request) -> String {
	let addr = req
		.extensions()
		.get::<ConnectInfo<SocketAddr>>()
		.map(|c| c.0)
		.unwrap_or_else(|| SocketAddr::new(IpAddr::from([0, 0, 0, 0]), 0));
	state.client_ip(req.headers(), &addr)
}
