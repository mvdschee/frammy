use super::{Limit, rule_for};

#[test]
fn preview_assets_get_the_burst_tier() {
	for path in
		["/artifacts/{id}/preview", "/artifacts/{id}/preview/", "/artifacts/{id}/preview/{*path}"]
	{
		assert_eq!(rule_for("GET", path).preset(), Limit::Asset.preset(), "{path}");
	}
	// A full page load plus a burst of reloads must not trip the limiter.
	assert!(Limit::Asset.preset().0 > Limit::Minimal.preset().0);
}
