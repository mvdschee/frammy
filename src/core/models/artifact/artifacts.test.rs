use super::{ArtifactKind, ArtifactTitle};
use crate::core::models::TITLE_MAX_CHARS;

#[test]
fn artifact_kind_accepts_supported_kinds() {
	assert_eq!(ArtifactKind::try_new("design").unwrap(), ArtifactKind::Design);
	assert_eq!(ArtifactKind::Design.as_str(), "design");
	assert_eq!(ArtifactKind::try_new("design_system").unwrap(), ArtifactKind::DesignSystem);
	assert_eq!(ArtifactKind::DesignSystem.as_str(), "design_system");
	assert!(ArtifactKind::try_new("writing").is_err());
	assert!(ArtifactKind::try_new("").is_err());
}

#[test]
fn artifact_kind_round_trips_through_json() {
	#[derive(serde::Deserialize)]
	struct Wrapper {
		kind: ArtifactKind,
	}

	for (raw, expected) in
		[("design", ArtifactKind::Design), ("design_system", ArtifactKind::DesignSystem)]
	{
		let parsed: Wrapper = serde_json::from_str(&format!(r#"{{"kind":"{raw}"}}"#)).unwrap();
		assert_eq!(parsed.kind, expected);
	}
	assert!(serde_json::from_str::<Wrapper>(r#"{"kind":"writing"}"#).is_err());
}

#[test]
fn artifact_title_is_trimmed_and_bounded() {
	let title = ArtifactTitle::try_new("  Landing page  ").unwrap();
	assert_eq!(title.to_string(), "Landing page");
	assert!(ArtifactTitle::try_new("   ").is_err());
	assert!(ArtifactTitle::try_new(&"a".repeat(TITLE_MAX_CHARS + 1)).is_err());
}
