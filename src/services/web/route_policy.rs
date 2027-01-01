//! Single route policy table: every registered endpoint declares both its
//! rate-limit tier and its explicit request-body cap. The limiter reads the
//! tier, the route macro attaches the body limit, and the coverage test checks
//! that every registered route has an entry in both dimensions.

use crate::core::models::config::StorageLimits;
use std::time::Duration;

/// Explicit JSON body cap for API routes.
pub(crate) const JSON_BODY_LIMIT: usize = 1024 * 1024;
/// Memory import body cap: the maximum tree content plus JSON escaping and
/// path overhead.
pub(crate) const MEMORY_IMPORT_BODY_LIMIT: usize = 2 * 1024 * 1024;

/// Severity-tiered rate-limit presets, tightest to loosest — one per volume
/// class. The comment on each variant names the endpoints that use it and
/// why the preset fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
	/// preview-token mint that precedes them, and one thumbnail image request
	/// per library/project card (captured on miss, replacing the per-card
	/// iframe asset burst; all asset paths share the route-pattern bucket).
	/// 100/min.
	Asset,
}

impl Limit {
	pub(crate) const fn preset(self) -> (u32, Duration) {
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

/// Named body cap attached to a route. Each policy arm chooses one explicitly;
/// only upload routes and memory import override the JSON cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyLimit {
	Json,
	MemoryImport,
	Upload,
}

impl BodyLimit {
	pub(crate) fn bytes(self, limits: &StorageLimits) -> usize {
		match self {
			BodyLimit::Json => JSON_BODY_LIMIT,
			BodyLimit::MemoryImport => MEMORY_IMPORT_BODY_LIMIT,
			BodyLimit::Upload => limits.upload_body_limit(),
		}
	}
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RoutePolicy {
	pub(crate) limit: Limit,
	pub(crate) body_limit: BodyLimit,
}

const fn policy(limit: Limit, body_limit: BodyLimit) -> RoutePolicy {
	RoutePolicy {
		limit,
		body_limit,
	}
}

/// The rule table: every limited endpoint as (method, path pattern) → tier and
/// body limit. Paths are matched without the `/api/v1` prefix. An unlisted
/// route returns `None` and both registration and the limiter fail closed
/// instead of guessing.
pub(crate) fn policy_for(method: &str, path: &str) -> Option<RoutePolicy> {
	// Axum's `get()` routes serve HEAD transparently; a HEAD request carries
	// the same rate-limit cost and no body, so it shares the GET rule.
	let uppercased = method.to_ascii_uppercase();
	let method = match uppercased.as_str() {
		"HEAD" => "GET",
		other => other,
	};
	Some(match (method, path) {
		// Public with essentially zero legitimate volume (no email delivery
		// in v1).
		("POST", "/auth/forgot-password") => policy(Limit::Critical, BodyLimit::Json),
		// The memory export is a local zip build per click — local IO only.
		("GET", "/user/memories/export") => policy(Limit::Critical, BodyLimit::Json),
		// Public credential brute force and stuffing. First-run setup uses
		// this same login route and carries the same tier.
		("POST", "/auth/login")
		| ("POST", "/auth/register")
		| ("POST", "/auth/reset-password") => policy(Limit::High, BodyLimit::Json),
		// Public but client-automated (rotation on access-token expiry,
		// leaving the app, the first-run probe on every page load).
		("POST", "/auth/refresh")
		| ("POST", "/auth/logout")
		| ("GET", "/auth/state")
		// Identity read per app boot / session check.
		| ("GET", "/auth/me") => policy(Limit::Minimal, BodyLimit::Json),
		// Interactive authenticated writes, plus the live model catalog read:
		// one external call per hit, but legitimate demand comes in bursts —
		// the admin form fetches one list per enabled provider on open, and
		// the local availability poll trickles alongside it in the same
		// pattern-keyed bucket.
		("POST", "/conversations")
		| ("PATCH" | "DELETE", "/conversations/{id}")
		| ("POST", "/conversations/{id}/messages")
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
		| ("GET", "/providers/{provider}/models") => policy(Limit::Low, BodyLimit::Json),
		// Multipart uploads carry a larger body cap than JSON payloads.
		("POST", "/conversations/{id}/attachments")
		| ("POST", "/projects/{id}/files") => policy(Limit::Low, BodyLimit::Upload),
		// Group and project list/detail reads: one local query per sidebar or
		// project page open. Conversation lists and message history are the
		// same read pattern.
		("GET", "/conversations")
		| ("GET", "/conversations/{id}/messages")
		| ("GET", "/groups")
		| ("GET", "/projects")
		| ("GET", "/projects/{id}")
		| ("GET", "/projects/{id}/files")
		| ("GET", "/projects/{id}/files/{*path}") => policy(Limit::Minimal, BodyLimit::Json),
		// Provider account totals: one external call per admin click; same
		// occasional pattern as the live model catalog.
		("GET", "/providers/{provider}/account-usage") => policy(Limit::Low, BodyLimit::Json),
		// Provider key presence and the instance settings document: one local
		// read per settings panel open.
		("GET", "/providers/keys") | ("GET", "/settings") => {
			policy(Limit::Minimal, BodyLimit::Json)
		},
		// Usage report: one local query, opened with the panel.
		("GET", "/usage") => policy(Limit::Minimal, BodyLimit::Json),
		// Artifact list/detail reads: one local query per sidebar open or
		// artifact click. The link list is one local query per dialog open.
		("GET", "/artifacts") | ("GET", "/artifacts/{id}")
		| ("GET", "/artifacts/{id}/links") => {
			policy(Limit::Minimal, BodyLimit::Json)
		},
		// Artifact preview: the studio iframe loads the page plus every
		// relative asset on each view and reload — automatic, many local reads
		// per view. The token segment precedes index.html and every asset. The
		// token mint and revoke ride the same burst around each load/teardown.
		// Card thumbnails: one image per library/project card, captured on a
		// miss or stale source and served from disk otherwise.
		("GET", "/artifacts/{id}/preview/{token}")
		| ("GET", "/artifacts/{id}/preview/{token}/")
		| ("GET", "/artifacts/{id}/preview/{token}/{*path}")
		| ("GET", "/artifacts/{id}/thumbnail")
		| ("POST" | "DELETE", "/artifacts/{id}/preview-token") => {
			policy(Limit::Asset, BodyLimit::Json)
		},
		// Interactive authenticated artifact writes: same tier as
		// conversation CRUD. The undo restore rides the same write tier, as
		// do the link add/remove (one dialog action per hit).
		("POST", "/artifacts") | ("PATCH" | "DELETE", "/artifacts/{id}")
		| ("POST", "/artifacts/restore")
		| ("POST", "/artifacts/{id}/links")
		| ("DELETE", "/artifacts/{id}/links/{to_id}") => policy(Limit::Low, BodyLimit::Json),
		// The stream attach is a long-lived read (one per conversation open
		// or reconnect), and stop is a rare click — both must never throttle
		// normal use.
		("GET", "/conversations/{id}/stream") | ("POST", "/conversations/{id}/stream/stop") => {
			policy(Limit::Minimal, BodyLimit::Json)
		},
		// Compaction status: one local query per conversation open and after
		// every send — automatic, never throttles normal use.
		("GET", "/conversations/{id}/compaction") => policy(Limit::Minimal, BodyLimit::Json),
		// Recent compaction runs: one local query per settings open.
		("GET", "/compactions") => policy(Limit::Minimal, BodyLimit::Json),
		// The trash views (settings "recently deleted" section): one local
		// query per settings open.
		("GET", "/conversations/trashed") | ("GET", "/user/memories/trashed")
		| ("GET", "/artifacts/trashed") => policy(Limit::Minimal, BodyLimit::Json),
		// Compact now: a full LLM round trip per click (the compaction model),
		// so it shares the external-call cap with instruction gather.
		("POST", "/conversations/{id}/compact") => policy(Limit::High, BodyLimit::Json),
		// Shared workspace files: fired per file card (render or download) —
		// a handful per reply, so interactive use stays far under the cap.
		("GET", "/conversations/{id}/files/{*path}") => policy(Limit::Minimal, BodyLimit::Json),
		// Workspace preview: the file-card iframe loads the shared HTML/SVG
		// plus every relative asset on each open and reload — automatic, many
		// local reads per view. The token mint and revoke ride the same burst
		// around each load/teardown, like the artifact preview above.
		("GET", "/conversations/{id}/preview/{token}/{*path}")
		| ("POST" | "DELETE", "/conversations/{id}/preview-token") => {
			policy(Limit::Asset, BodyLimit::Json)
		},
		// Attachment thumbnails and file chips: one automatic read each per view.
		("GET", "/attachments/{id}") => policy(Limit::Minimal, BodyLimit::Json),
		// Memory list: one local query per settings open.
		("GET", "/user/memories") => policy(Limit::Minimal, BodyLimit::Json),
		// Background memory extraction status: one local query per settings
		// open.
		("GET", "/user/memories/runs") => policy(Limit::Minimal, BodyLimit::Json),
		// Admin background task run log: one local query per admin panel open.
		("GET", "/admin/tasks/runs") => policy(Limit::Minimal, BodyLimit::Json),
		// Admin model verification status list: one local read per panel open.
		("GET", "/admin/providers/{provider}/verify") => {
			policy(Limit::Minimal, BodyLimit::Json)
		},
		// Memory import carries a larger batch body cap than ordinary JSON.
		("POST", "/user/memories/import") => policy(Limit::Medium, BodyLimit::MemoryImport),
		// Occasional authenticated writes and admin actions.
		("PATCH", "/auth/me")
		| ("PUT" | "DELETE", "/providers/{provider}/key")
		| ("PUT", "/settings")
		| ("GET" | "PUT", "/user/settings")
		| ("GET" | "PUT" | "DELETE", "/user/memories/{*path}")
		// The undo restore: occasional interactive write, same tier as the
		// other memory writes.
		| ("POST", "/user/memories/restore")
		| ("POST", "/user/instruction/apply")
		| ("GET" | "POST" | "DELETE", "/admin/whitelist")
		| ("POST", "/admin/providers/{provider}/verify")
		// Explicit admin model-list refresh (fetch + transactional price
		// seeding): an occasional admin action like verification.
		| ("POST", "/admin/providers/{provider}/models/refresh")
		// Admin task trigger: wakes one job's loop; an occasional admin
		// action like verification.
		| ("POST", "/admin/tasks/{name}/run")
		| ("GET" | "PUT", "/admin/pricing") => policy(Limit::Medium, BodyLimit::Json),
		// Admin pricing delete: a cleanup clears many rows one click at a
		// time, so it gets the loosest cap instead of the occasional-write tier.
		("DELETE", "/admin/pricing/{provider}/{*model}") => {
			policy(Limit::Minimal, BodyLimit::Json)
		},
		// The gather flow makes a full LLM round trip per click (an external
		// HTTP call to the user's provider), so it shares the external-call
		// cap with the live model list.
		("POST", "/user/instruction/gather") => policy(Limit::High, BodyLimit::Json),
		_ => return None,
	})
}

/// Looks up the explicit body cap for one route registration. The upload cap
/// comes from the operator's limits, passed in from the setup flow; missing
/// policy entries panic while the router is built (and the coverage test fails).
pub(crate) fn body_limit_for(method: &str, path: &str, limits: &StorageLimits) -> usize {
	let method = method.to_ascii_uppercase();
	policy_for(&method, path)
		.unwrap_or_else(|| panic!("missing route policy (tier + body limit) for {method} {path}"))
		.body_limit
		.bytes(limits)
}
