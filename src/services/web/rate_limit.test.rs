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
