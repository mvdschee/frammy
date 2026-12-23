use super::{ArtifactKind, ArtifactTitle};
use crate::core::models::TITLE_MAX_CHARS;

#[test]
fn artifact_kind_accepts_only_design() {
	assert_eq!(ArtifactKind::try_new("design").unwrap(), ArtifactKind::Design);
	assert_eq!(ArtifactKind::Design.as_str(), "design");
	assert!(ArtifactKind::try_new("design_system").is_err());
	assert!(ArtifactKind::try_new("writing").is_err());
	assert!(ArtifactKind::try_new("").is_err());
}

#[test]
fn artifact_title_is_trimmed_and_bounded() {
	let title = ArtifactTitle::try_new("  Landing page  ").unwrap();
	assert_eq!(title.to_string(), "Landing page");
	assert!(ArtifactTitle::try_new("   ").is_err());
	assert!(ArtifactTitle::try_new(&"a".repeat(TITLE_MAX_CHARS + 1)).is_err());
}
