use super::{Limit, rule_for};

#[test]
fn preview_assets_get_the_burst_tier() {
	for path in [
		"/artifacts/{id}/preview/{token}",
		"/artifacts/{id}/preview/{token}/",
		"/artifacts/{id}/preview/{token}/{*path}",
	] {
		assert_eq!(rule_for("GET", path).preset(), Limit::Asset.preset(), "{path}");
	}
	assert_eq!(rule_for("POST", "/artifacts/{id}/preview-token").preset(), Limit::Asset.preset());
	assert_eq!(rule_for("DELETE", "/artifacts/{id}/preview-token").preset(), Limit::Asset.preset());
	// A full page load plus a burst of reloads must not trip the limiter.
	assert!(Limit::Asset.preset().0 > Limit::Minimal.preset().0);
}

#[test]
fn invite_routes_have_explicit_tiers() {
	assert_eq!(rule_for("POST", "/auth/register").preset(), Limit::High.preset());
	assert_eq!(rule_for("GET", "/admin/whitelist").preset(), Limit::Medium.preset());
	assert_eq!(rule_for("POST", "/admin/whitelist").preset(), Limit::Medium.preset());
	assert_eq!(rule_for("DELETE", "/admin/whitelist").preset(), Limit::Medium.preset());
}
