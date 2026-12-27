use crate::{
	Error,
	core::models::auth::Claims,
	services::web::{
		HttpServerState,
		middleware::{PreviewGrant, internal_error, map_error, request_client_ip},
	},
};
use axum::{
	extract::{MatchedPath, Request, State},
	http::HeaderValue,
	middleware::Next,
	response::Response,
};
use std::{
	collections::HashMap,
	sync::Mutex,
	time::{Duration, Instant},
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
	/// rows. 30/min.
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
/// Paths are matched without the `/api/v1` prefix. An unlisted route returns
/// `None` and the limiter fails closed instead of guessing a tier.
fn rule_for(method: &str, path: &str) -> Option<Limit> {
	Some(match (method, path) {
		// Public with essentially zero legitimate volume (no email delivery
		// in v1).
		("POST", "/auth/forgot-password") => Limit::Critical,
		// Public credential brute force and stuffing. First-run setup uses
		// this same login route and carries the same tier.
		("POST", "/auth/login")
		| ("POST", "/auth/register")
		| ("POST", "/auth/reset-password") => Limit::High,
		// Public but client-automated (rotation on access-token expiry,
		// leaving the app, the first-run probe on every page load).
		("POST", "/auth/refresh")
		| ("POST", "/auth/logout")
		| ("GET", "/auth/state")
		// Identity read per app boot / session check.
		| ("GET", "/auth/me") => Limit::Minimal,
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
		// project page open. Conversation lists and message history are the
		// same read pattern.
		("GET", "/conversations")
		| ("GET", "/conversations/{id}/messages")
		| ("GET", "/groups")
		| ("GET", "/projects")
		| ("GET", "/projects/{id}")
		| ("GET", "/projects/{id}/files")
		| ("GET", "/projects/{id}/files/{*path}") => Limit::Minimal,
		// Provider account totals: one external call per admin click; same
		// occasional pattern as the live model catalog.
		("GET", "/providers/{provider}/account-usage") => Limit::Low,
		// Provider key presence and the instance settings document: one local
		// read per settings panel open.
		("GET", "/providers/keys") | ("GET", "/settings") => Limit::Minimal,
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
		// Memory list: one local query per settings open.
		("GET", "/user/memories") => Limit::Minimal,
		// Background memory extraction status: one local query per settings
		// open.
		("GET", "/user/memories/runs") => Limit::Minimal,
		// Admin memory run status list: one local query per admin panel open
		// and while a triggered pass is running.
		("GET", "/admin/memories/runs") => Limit::Minimal,
		// Admin model verification status list: one local read per panel open.
		("GET", "/admin/providers/{provider}/verify") => Limit::Minimal,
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
		// Explicit admin model-list refresh (fetch + transactional price
		// seeding): an occasional admin action like verification.
		| ("POST", "/admin/providers/{provider}/models/refresh")
		| ("POST", "/admin/memories/run")
		| ("GET" | "PUT", "/admin/pricing") => Limit::Medium,
		// Admin pricing delete: a cleanup clears many rows one click at a
		// time, so it gets the loosest cap instead of the occasional-write tier.
		("DELETE", "/admin/pricing/{provider}/{*model}") => Limit::Minimal,
		// The gather flow makes a full LLM round trip per click (an external
		// HTTP call to the user's provider), so it shares the external-call
		// cap with the live model list.
		("POST", "/user/instruction/gather") => Limit::High,
		_ => return None,
	})
}

/// Outer pre-auth per-IP cap applied to every API request before token
/// verification, auth middleware, or body extraction. Sized above normal
/// interactive and asset bursts while bounding unauthenticated work.
const OUTER_IP_LIMIT: u32 = 300;
const OUTER_IP_WINDOW_SECS: u64 = 60;

/// Bounded limiter map capacity. Once full of live entries a new key fails
/// closed with 429 until expired entries are swept.
const RATE_LIMIT_MAX_ENTRIES: usize = 8192;
const SWEEP_INTERVAL: Duration = Duration::from_secs(1);

struct LimiterEntry {
	count: u64,
	expires_at: Instant,
}

struct StoreState {
	entries: HashMap<String, LimiterEntry>,
	last_sweep: Instant,
}

/// Bounded fixed-window rate-limit storage, separate from the reset-token
/// cache. Expired entries are swept periodically and before capacity
/// decisions; when full of live entries the store reports over-capacity so
/// callers fail closed instead of growing without bound.
pub struct RateLimitStore {
	state: Mutex<StoreState>,
	capacity: usize,
}

pub(crate) enum HitOutcome {
	Counted {
		count: u64,
		retry_after_secs: u64,
	},
	OverCapacity {
		retry_after_secs: u64,
	},
}

impl RateLimitStore {
	pub fn new() -> Self {
		Self::with_capacity(RATE_LIMIT_MAX_ENTRIES)
	}

	pub(crate) fn with_capacity(capacity: usize) -> Self {
		Self {
			state: Mutex::new(StoreState {
				entries: HashMap::new(),
				last_sweep: Instant::now(),
			}),
			capacity,
		}
	}

	pub(crate) fn hit(&self, key: &str, window_secs: u64) -> crate::Result<HitOutcome> {
		let mut state = self.state.lock().map_err(|_| Error::LockPoisoned)?;
		let now = Instant::now();

		if now.saturating_duration_since(state.last_sweep) >= SWEEP_INTERVAL {
			sweep_entries(&mut state.entries, now);
			state.last_sweep = now;
		}

		if let Some(entry) = state.entries.get_mut(key) {
			if entry.expires_at > now {
				entry.count = entry.count.saturating_add(1);
				return Ok(HitOutcome::Counted {
					count: entry.count,
					retry_after_secs: retry_after_seconds(entry.expires_at, now),
				});
			}
			state.entries.remove(key);
		}

		if state.entries.len() >= self.capacity {
			sweep_entries(&mut state.entries, now);
			state.last_sweep = now;
			if state.entries.len() >= self.capacity {
				let retry_after_secs = state
					.entries
					.values()
					.map(|entry| entry.expires_at)
					.min()
					.map(|expires_at| retry_after_seconds(expires_at, now))
					.unwrap_or_else(|| window_secs.max(1));
				return Ok(HitOutcome::OverCapacity {
					retry_after_secs,
				});
			}
		}

		let expires_at = now.checked_add(Duration::from_secs(window_secs)).unwrap_or(now);
		state.entries.insert(
			key.to_string(),
			LimiterEntry {
				count: 1,
				expires_at,
			},
		);
		Ok(HitOutcome::Counted {
			count: 1,
			retry_after_secs: window_secs.max(1),
		})
	}
}

impl Default for RateLimitStore {
	fn default() -> Self {
		Self::new()
	}
}

fn sweep_entries(entries: &mut HashMap<String, LimiterEntry>, now: Instant) {
	entries.retain(|_, entry| entry.expires_at > now);
}

fn retry_after_seconds(expires_at: Instant, now: Instant) -> u64 {
	let remaining = expires_at.saturating_duration_since(now);
	let seconds = remaining.as_nanos().div_ceil(1_000_000_000);
	u64::try_from(seconds).unwrap_or(u64::MAX).max(1)
}

fn check_limit(
	state: &HttpServerState,
	key: &str,
	limit: u64,
	window_secs: u64,
) -> crate::Result<Option<Response>> {
	match state.rate_limits.hit(key, window_secs)? {
		HitOutcome::Counted {
			count,
			..
		} if count <= limit => Ok(None),
		HitOutcome::Counted {
			retry_after_secs,
			..
		}
		| HitOutcome::OverCapacity {
			retry_after_secs,
		} => Ok(Some(rate_limited_response(retry_after_secs))),
	}
}

/// Wraps a route group with the outer pre-auth IP limiter.
pub fn outer_enforced(
	router: axum::Router<HttpServerState>,
	state: &HttpServerState,
) -> axum::Router<HttpServerState> {
	router.layer(axum::middleware::from_fn_with_state(state.clone(), enforce_outer))
}

/// Outer pre-auth limiter: one per-IP fixed-window cap across all API
/// requests, running before auth middleware and body extraction. Missing
/// peer information fails closed rather than sharing a `0.0.0.0` bucket.
pub async fn enforce_outer(
	State(state): State<HttpServerState>,
	req: Request,
	next: Next,
) -> Response {
	let key = match request_client_ip(&state, &req) {
		Ok(ip) => format!("outer:ip:{ip}"),
		Err(e) => return map_error(e),
	};

	match check_limit(&state, &key, u64::from(OUTER_IP_LIMIT), OUTER_IP_WINDOW_SECS) {
		Ok(None) => next.run(req).await,
		Ok(Some(res)) => res,
		Err(e) => map_error(e),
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

/// The inner limiter middleware: looks the endpoint up in `rule_for` and
/// counts one fixed-window hit per caller — the authenticated user when
/// claims or a preview grant are present, the client IP for public routes.
/// Unlisted routes fail closed with a 500 instead of guessing a tier.
pub async fn enforce(State(state): State<HttpServerState>, req: Request, next: Next) -> Response {
	let method = req.method().as_str().to_owned();
	let Some(path) = req
		.extensions()
		.get::<MatchedPath>()
		.map(|p| p.as_str().trim_start_matches("/api/v1").to_owned())
	else {
		return next.run(req).await;
	};
	let Some(level) = rule_for(&method, &path) else {
		return internal_error("rate limit rule missing", &format!("{method} {path}"));
	};

	let identity = match req.extensions().get::<Claims>() {
		Some(claims) => format!("user:{}", claims.sub),
		None => match req.extensions().get::<PreviewGrant>() {
			Some(grant) => format!("user:{}", grant.user_id),
			None => match request_client_ip(&state, &req) {
				Ok(ip) => format!("ip:{ip}"),
				Err(e) => return map_error(e),
			},
		},
	};
	let key = format!("limit:{method}:{path}:{identity}");
	let (limit, window) = level.preset();

	match check_limit(&state, &key, u64::from(limit), window.as_secs()) {
		Ok(None) => next.run(req).await,
		Ok(Some(res)) => res,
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

#[cfg(test)]
#[path = "rate_limit.test.rs"]
mod tests;
