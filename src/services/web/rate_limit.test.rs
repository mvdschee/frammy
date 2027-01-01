use super::{HitOutcome, Limit, RateLimitStore, rule_for};
use crate::services::web::route_policy::{BodyLimit, policy_for};
use std::time::Duration;

fn tier(method: &str, path: &str) -> Limit {
	rule_for(method, path).unwrap_or_else(|| panic!("missing rule for {method} {path}"))
}

#[test]
fn preview_assets_get_the_burst_tier() {
	for path in [
		"/artifacts/{id}/preview/{token}",
		"/artifacts/{id}/preview/{token}/",
		"/artifacts/{id}/preview/{token}/{*path}",
	] {
		assert_eq!(tier("GET", path).preset(), Limit::Asset.preset(), "{path}");
	}
	assert_eq!(tier("POST", "/artifacts/{id}/preview-token").preset(), Limit::Asset.preset());
	assert_eq!(tier("DELETE", "/artifacts/{id}/preview-token").preset(), Limit::Asset.preset());
	// A full page load plus a burst of reloads must not trip the limiter.
	assert!(Limit::Asset.preset().0 > Limit::Minimal.preset().0);
}

#[test]
fn artifact_thumbnail_gets_the_asset_tier() {
	assert_eq!(tier("GET", "/artifacts/{id}/thumbnail").preset(), Limit::Asset.preset());
	assert_eq!(
		tier("HEAD", "/artifacts/{id}/thumbnail").preset(),
		tier("GET", "/artifacts/{id}/thumbnail").preset()
	);
}

#[test]
fn head_serves_the_get_route_and_shares_its_rule() {
	assert_eq!(
		tier("HEAD", "/artifacts/{id}/preview/{token}/{*path}").preset(),
		tier("GET", "/artifacts/{id}/preview/{token}/{*path}").preset()
	);
	assert_eq!(
		tier("HEAD", "/conversations/{id}/preview/{token}/{*path}").preset(),
		tier("GET", "/conversations/{id}/preview/{token}/{*path}").preset()
	);
}

#[test]
fn workspace_preview_assets_get_the_burst_tier() {
	assert_eq!(
		tier("GET", "/conversations/{id}/preview/{token}/{*path}").preset(),
		Limit::Asset.preset()
	);
	assert_eq!(tier("POST", "/conversations/{id}/preview-token").preset(), Limit::Asset.preset());
	assert_eq!(tier("DELETE", "/conversations/{id}/preview-token").preset(), Limit::Asset.preset());
}

#[test]
fn invite_setup_and_pricing_refresh_routes_have_explicit_tiers() {
	assert_eq!(tier("POST", "/auth/login").preset(), Limit::High.preset());
	assert_eq!(tier("POST", "/auth/register").preset(), Limit::High.preset());
	assert_eq!(tier("GET", "/admin/whitelist").preset(), Limit::Medium.preset());
	assert_eq!(tier("POST", "/admin/whitelist").preset(), Limit::Medium.preset());
	assert_eq!(tier("DELETE", "/admin/whitelist").preset(), Limit::Medium.preset());
	assert_eq!(
		tier("POST", "/admin/providers/{provider}/models/refresh").preset(),
		Limit::Medium.preset()
	);
}

#[test]
fn artifact_link_routes_split_read_and_write_tiers() {
	assert_eq!(tier("GET", "/artifacts/{id}/links").preset(), Limit::Minimal.preset());
	assert_eq!(tier("POST", "/artifacts/{id}/links").preset(), Limit::Low.preset());
	assert_eq!(tier("DELETE", "/artifacts/{id}/links/{to_id}").preset(), Limit::Low.preset());
}

#[test]
fn unlisted_routes_fail_closed() {
	assert!(rule_for("GET", "/not-a-route").is_none());
	assert!(rule_for("POST", "/conversations/{id}/not-a-route").is_none());
}

#[test]
fn every_registered_route_has_an_explicit_tier() {
	// Keep this list in sync with routes/mod.rs. An endpoint missing here
	// would fail closed at runtime; the test catches it before deployment.
	let routes: &[(&str, &str)] = &[
		("POST", "/auth/register"),
		("POST", "/auth/login"),
		("POST", "/auth/refresh"),
		("POST", "/auth/logout"),
		("POST", "/auth/forgot-password"),
		("POST", "/auth/reset-password"),
		("GET", "/auth/state"),
		("GET", "/auth/me"),
		("PATCH", "/auth/me"),
		("GET", "/providers/keys"),
		("PUT", "/providers/{provider}/key"),
		("DELETE", "/providers/{provider}/key"),
		("GET", "/settings"),
		("PUT", "/settings"),
		("GET", "/providers/{provider}/models"),
		("GET", "/providers/{provider}/account-usage"),
		("GET", "/user/settings"),
		("PUT", "/user/settings"),
		("GET", "/user/memories"),
		("POST", "/user/memories/import"),
		("GET", "/user/memories/export"),
		("GET", "/user/memories/trashed"),
		("POST", "/user/memories/restore"),
		("GET", "/user/memories/runs"),
		("PUT", "/user/memories/{*path}"),
		("DELETE", "/user/memories/{*path}"),
		("POST", "/user/instruction/gather"),
		("POST", "/user/instruction/apply"),
		("GET", "/usage"),
		("POST", "/conversations"),
		("GET", "/conversations"),
		("GET", "/conversations/trashed"),
		("POST", "/conversations/bulk-delete"),
		("POST", "/conversations/restore"),
		("PATCH", "/conversations/{id}"),
		("DELETE", "/conversations/{id}"),
		("POST", "/groups"),
		("GET", "/groups"),
		("PATCH", "/groups/{id}"),
		("DELETE", "/groups/{id}"),
		("GET", "/conversations/{id}/messages"),
		("POST", "/conversations/{id}/messages"),
		("GET", "/conversations/{id}/compaction"),
		("POST", "/conversations/{id}/compact"),
		("GET", "/compactions"),
		("GET", "/conversations/{id}/files/{*path}"),
		("GET", "/conversations/{id}/preview/{token}/{*path}"),
		("POST", "/conversations/{id}/preview-token"),
		("DELETE", "/conversations/{id}/preview-token"),
		("GET", "/conversations/{id}/stream"),
		("POST", "/conversations/{id}/stream/stop"),
		("POST", "/conversations/{id}/attachments"),
		("GET", "/attachments/{id}"),
		("POST", "/artifacts"),
		("GET", "/artifacts"),
		("GET", "/artifacts/{id}"),
		("PATCH", "/artifacts/{id}"),
		("DELETE", "/artifacts/{id}"),
		("GET", "/artifacts/{id}/links"),
		("POST", "/artifacts/{id}/links"),
		("DELETE", "/artifacts/{id}/links/{to_id}"),
		("GET", "/artifacts/{id}/thumbnail"),
		("POST", "/artifacts/{id}/preview-token"),
		("DELETE", "/artifacts/{id}/preview-token"),
		("POST", "/projects"),
		("GET", "/projects"),
		("GET", "/projects/{id}"),
		("PATCH", "/projects/{id}"),
		("DELETE", "/projects/{id}"),
		("GET", "/projects/{id}/files"),
		("POST", "/projects/{id}/files"),
		("GET", "/projects/{id}/files/{*path}"),
		("GET", "/artifacts/{id}/preview/{token}"),
		("GET", "/artifacts/{id}/preview/{token}/"),
		("GET", "/artifacts/{id}/preview/{token}/{*path}"),
		("POST", "/admin/whitelist"),
		("GET", "/admin/whitelist"),
		("DELETE", "/admin/whitelist"),
		("POST", "/admin/providers/{provider}/verify"),
		("GET", "/admin/providers/{provider}/verify"),
		("POST", "/admin/providers/{provider}/models/refresh"),
		("GET", "/admin/pricing"),
		("PUT", "/admin/pricing"),
		("DELETE", "/admin/pricing/{provider}/{*model}"),
		("POST", "/admin/tasks/{name}/run"),
		("GET", "/admin/tasks/runs"),
	];
	for (method, path) in routes {
		let policy = policy_for(method, path)
			.unwrap_or_else(|| panic!("missing route policy for {method} {path}"));
		assert!(
			policy.body_limit.bytes(&crate::core::models::config::StorageLimits::defaults()) > 0,
			"zero body limit for {method} {path}"
		);
	}
	// Non-default caps are declared on the same table rows as their tiers.
	assert_eq!(
		policy_for("POST", "/user/memories/import").expect("import policy").body_limit,
		BodyLimit::MemoryImport
	);
	assert_eq!(
		policy_for("POST", "/conversations/{id}/attachments")
			.expect("attachment upload policy")
			.body_limit,
		BodyLimit::Upload
	);
	assert_eq!(
		policy_for("POST", "/projects/{id}/files").expect("project upload policy").body_limit,
		BodyLimit::Upload
	);
	assert_eq!(
		policy_for("POST", "/conversations/{id}/messages").expect("message policy").body_limit,
		BodyLimit::Json
	);
}

#[test]
fn limiter_storage_bounds_capacity_and_reports_over_capacity() {
	let store = RateLimitStore::with_capacity(2);
	assert!(matches!(
		store.hit("a", 60).unwrap(),
		HitOutcome::Counted {
			count: 1,
			..
		}
	));
	assert!(matches!(
		store.hit("a", 60).unwrap(),
		HitOutcome::Counted {
			count: 2,
			..
		}
	));
	assert!(matches!(
		store.hit("b", 60).unwrap(),
		HitOutcome::Counted {
			count: 1,
			..
		}
	));
	// At capacity, a brand-new key fails closed while existing keys continue.
	match store.hit("c", 60).unwrap() {
		HitOutcome::OverCapacity {
			retry_after_secs,
		} => assert!(retry_after_secs >= 1),
		_ => panic!("expected over-capacity for a new key"),
	}
	assert!(matches!(
		store.hit("a", 60).unwrap(),
		HitOutcome::Counted {
			count: 3,
			..
		}
	));
}

#[test]
fn limiter_storage_sweeps_expired_entries_before_rejecting() {
	let store = RateLimitStore::with_capacity(1);
	assert!(matches!(
		store.hit("expired", 0).unwrap(),
		HitOutcome::Counted {
			count: 1,
			..
		}
	));
	std::thread::sleep(Duration::from_millis(2));
	// The expired entry is swept when capacity is checked, so a new key fits.
	assert!(matches!(
		store.hit("fresh", 60).unwrap(),
		HitOutcome::Counted {
			count: 1,
			..
		}
	));
}
