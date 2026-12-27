//! Rate limiter: per-endpoint request limits based on the `Limit` enum tiers.

// Rate limiting is transport policy, not domain logic: it lives here in the
// web layer and the core handlers stay pure (no cache, no limits). Every
// limited endpoint is listed once in `rule_for`; anything unlisted falls
// back to `Minimal`, so a new endpoint is never unlimited by omission. The
// `enforce` middleware is installed once per route group (`enforced` here +
// `protected`/`admin_only` in middleware.rs) and runs after routing — so it
// sees the matched path — and inside the auth middleware, so it sees the
// caller's claims.
use crate::{
	Error,
	core::models::auth::Claims,
	services::web::{
		HttpServerState,
		middleware::{PreviewGrant, map_error},
	},
};
use axum::{
	extract::{ConnectInfo, MatchedPath, Request, State},
	http::HeaderValue,
	middleware::Next,
	response::Response,
};
use std::{
	net::{IpAddr, SocketAddr},
	time::Duration,
};

/// Severity-tiered rate-limit presets, tightest to loosest — one per volume
/// class. The comment on each variant names the endpoints that use it and
/// why the preset fits.
pub(crate) enum Limit {
	/// Public endpoint with essentially zero legitimate volume:
	/// forgot_password hands out no email in v1, so traffic is spam or
	/// probing. 3/hour.
	Critical,
	/// Public credential endpoints (login, register, reset_password), where
	/// abuse is brute force or credential stuffing. 5/min.
	High,
	/// Occasional authenticated writes and admin actions: display name,
	/// provider keys, settings, whitelist management and model verification.
	/// 10/min.
	Medium,
	/// Interactive authenticated writes: chat sends and conversation CRUD.
	/// Also the live model catalog read: one external call per hit, but the
	/// admin provider form fires one per enabled provider on open and the
	/// local availability poll adds a steady trickle — and the limiter keys
	/// on the route pattern, so every provider shares one bucket. 20/min.
	Low,
	/// Public endpoints clients call automatically (refresh on access-token
	/// expiry, logout, the first-run probe): must never throttle normal use.
	/// Also admin pricing delete, where a cleanup burst is many single-click
	/// rows. 30/min. Also the fallback for endpoints not in the rule table,
	/// so nothing ships unlimited by omission.
	Minimal,
	/// Local static reads loaded in whole batches per view: the artifact
	/// preview page plus every relative asset on each iframe load/reload, the
	/// preview-token mint that precedes them, and one iframe per card in the
	/// artifact library (all asset paths share the route-pattern bucket).
	/// 100/min.
	Asset,
}

impl Limit {
	const fn preset(self) -> (u32, Duration) {
		match self {
			Limit::Critical => (3, Duration::from_secs(60 * 60)),
			Limit::High => (5, Duration::from_secs(60)),
			Limit::Medium => (10, Duration::from_secs(60)),
			Limit::Low => (20, Duration::from_secs(60)),
			Limit::Minimal => (30, Duration::from_secs(60)),
			Limit::Asset => (100, Duration::from_secs(60)),
		}
	}
}

/// The rule table: every limited endpoint as (method, path pattern) → level.
/// Paths are matched without the `/api/v1` prefix; anything unlisted falls
/// back to [`Limit::Minimal`].
fn rule_for(method: &str, path: &str) -> Limit {
	match (method, path) {
		// Public with essentially zero legitimate volume (no email delivery
		// in v1).
		("POST", "/auth/forgot-password") => Limit::Critical,
		// Public credential brute force and stuffing.
		("POST", "/auth/login") | ("POST", "/auth/register") | ("POST", "/auth/reset-password") => {
			Limit::High
		},
		// Public but client-automated (rotation on access-token expiry,
		// leaving the app, the first-run probe on every page load).
		("POST", "/auth/refresh") | ("POST", "/auth/logout") | ("GET", "/auth/state") => {
			Limit::Minimal
		},
		// Interactive authenticated writes, plus the live model catalog read:
		// one external call per hit, but legitimate demand comes in bursts —
		// the admin form fetches one list per enabled provider on open, and
		// the local availability poll trickles alongside it in the same
		// pattern-keyed bucket.
		("POST", "/conversations")
		| ("PATCH" | "DELETE", "/conversations/{id}")
		| ("POST", "/conversations/{id}/messages")
		| ("POST", "/conversations/{id}/attachments")
		// The bulk delete and the undo restore: interactive conversation
		// writes, same tier as the single-item CRUD above.
		| ("POST", "/conversations/bulk-delete")
		| ("POST", "/conversations/restore")
		// Sidebar group and project writes: interactive container CRUD, same
		// tier as conversation CRUD.
		| ("POST", "/groups")
		| ("PATCH" | "DELETE", "/groups/{id}")
		| ("POST", "/projects")
		| ("PATCH" | "DELETE", "/projects/{id}")
		// Project file uploads: interactive writes, same tier as the
		// conversation attachment upload.
		| ("POST", "/projects/{id}/files")
		| ("GET", "/providers/{provider}/models") => Limit::Low,
		// Group and project list/detail reads: one local query per sidebar or
		// project page open.
		("GET", "/groups")
		| ("GET", "/projects")
		| ("GET", "/projects/{id}")
		| ("GET", "/projects/{id}/files")
		| ("GET", "/projects/{id}/files/{*path}") => Limit::Minimal,
		// Provider account totals: one external call per admin click; same
		// occasional pattern as the live model catalog.
		("GET", "/providers/{provider}/account-usage") => Limit::Low,
		// Usage report: one local query, opened with the panel.
		("GET", "/usage") => Limit::Minimal,
		// Artifact list/detail reads: one local query per sidebar open or
		// artifact click.
		("GET", "/artifacts") | ("GET", "/artifacts/{id}") => Limit::Minimal,
		// Artifact preview: the studio iframe loads the page plus every
		// relative asset on each view and reload — automatic, many local reads
		// per view, and the library renders one iframe preview per card. The
		// token segment precedes index.html and every asset. The token mint and
		// revoke ride the same burst around each load/teardown.
		("GET", "/artifacts/{id}/preview/{token}")
		| ("GET", "/artifacts/{id}/preview/{token}/")
		| ("GET", "/artifacts/{id}/preview/{token}/{*path}")
		| ("POST" | "DELETE", "/artifacts/{id}/preview-token") => Limit::Asset,
		// Interactive authenticated artifact writes: same tier as
		// conversation CRUD.
		("POST", "/artifacts") | ("PATCH" | "DELETE", "/artifacts/{id}") => Limit::Low,
		// The stream attach is a long-lived read (one per conversation open
		// or reconnect), and stop is a rare click — both must never throttle
		// normal use.
		("GET", "/conversations/{id}/stream") | ("POST", "/conversations/{id}/stream/stop") => {
			Limit::Minimal
		},
		// Compaction status: one local query per conversation open and after
		// every send — automatic, never throttles normal use.
		("GET", "/conversations/{id}/compaction") => Limit::Minimal,
		// Recent compaction runs: one local query per settings open.
		("GET", "/compactions") => Limit::Minimal,
		// The trash views (settings "recently deleted" section): one local
		// query per settings open.
		("GET", "/conversations/trashed") | ("GET", "/user/memories/trashed") => Limit::Minimal,
		// Compact now: a full LLM round trip per click (the compaction model),
		// so it shares the external-call cap with instruction gather.
		("POST", "/conversations/{id}/compact") => Limit::High,
		// Shared workspace files: fired per file card (render or download) —
		// a handful per reply, so interactive use stays far under the cap.
		("GET", "/conversations/{id}/files/{*path}") => Limit::Minimal,
		// Attachment thumbnails and file chips: one automatic read each per view.
		("GET", "/attachments/{id}") => Limit::Minimal,
		// The memory export is a local zip build per click — local IO only.
		("GET", "/user/memories/export") => Limit::Critical,
		// Background memory extraction status: one local query per settings
		// open.
		("GET", "/user/memories/runs") => Limit::Minimal,
		// Admin memory run status list: one local query per admin panel open
		// and while a triggered pass is running.
		("GET", "/admin/memories/runs") => Limit::Minimal,
		// Occasional authenticated writes and admin actions.
		("PATCH", "/auth/me")
		| ("PUT" | "DELETE", "/providers/{provider}/key")
		| ("PUT", "/settings")
		| ("GET" | "PUT", "/user/settings")
		| ("GET" | "PUT" | "DELETE", "/user/memories/{*path}")
		| ("POST", "/user/memories/import")
		// The undo restore: occasional interactive write, same tier as the
		// other memory writes.
		| ("POST", "/user/memories/restore")
		| ("POST", "/user/instruction/apply")
		| ("GET" | "POST" | "DELETE", "/admin/whitelist")
		| ("POST", "/admin/providers/{provider}/verify")
		| ("POST", "/admin/memories/run")
		| ("GET" | "PUT", "/admin/pricing") => Limit::Medium,
		// Admin pricing delete: a cleanup clears many rows one click at a
		// time, so it gets the loosest cap instead of the occasional-write tier.
		("DELETE", "/admin/pricing/{provider}/{*model}") => Limit::Minimal,
		// The gather flow makes a full LLM round trip per click (an external
		// HTTP call to the user's provider), so it shares the external-call
		// cap with the live model list.
		("POST", "/user/instruction/gather") => Limit::High,
		_ => Limit::Minimal,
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
/// one fixed-window hit per caller — the authenticated user when claims or a
/// preview grant are present, the client IP for public routes. Requests without
/// a matched path pass through.
pub async fn enforce(State(state): State<HttpServerState>, req: Request, next: Next) -> Response {
	let method = req.method().as_str().to_owned();
	let Some(path) = req
		.extensions()
		.get::<MatchedPath>()
		.map(|p| p.as_str().trim_start_matches("/api/v1").to_owned())
	else {
		return next.run(req).await;
	};
	let level = rule_for(&method, &path);

	let identity = match req.extensions().get::<Claims>() {
		Some(claims) => format!("user:{}", claims.sub),
		None => match req.extensions().get::<PreviewGrant>() {
			Some(grant) => format!("user:{}", grant.user_id),
			None => format!("ip:{}", request_ip(&state, &req)),
		},
	};
	let key = format!("limit:{method}:{path}:{identity}");
	let (limit, window) = level.preset();

	match state.cache.increment(&key, window.as_secs()) {
		Ok((count, secs_left)) if count <= u64::from(limit) => next.run(req).await,
		// The limiter is a fixed window: the counter expiry doubles as the
		// earliest moment a rejected request can go through again.
		Ok((_, secs_left)) => rate_limited_response(secs_left),
		Err(e) => map_error(e),
	}
}

/// 429 with the window's remaining seconds as `Retry-After`, so well-behaved
/// clients can self-throttle instead of polling.
fn rate_limited_response(secs_left: u64) -> Response {
	let mut res = map_error(Error::RateLimited);
	if let Ok(value) = HeaderValue::try_from(secs_left.to_string()) {
		res.headers_mut().insert("Retry-After", value);
	}
	res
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
	state.client_ip(req.headers(), &addr).to_string()
}

#[cfg(test)]
#[path = "rate_limit.test.rs"]
mod tests;
