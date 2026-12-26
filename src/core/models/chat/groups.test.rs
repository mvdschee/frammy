use super::GroupName;
use crate::Result;
use crate::{Error, core::models::auth::UserId};

#[test]
fn group_name_trims_and_bounds() -> Result<()> {
	assert_eq!(GroupName::try_new("  SON  ")?.to_string(), "SON");
	assert!(matches!(GroupName::try_new("   "), Err(Error::Chat(_))));
	let long = "x".repeat(61);
	assert!(matches!(GroupName::try_new(&long), Err(Error::Chat(_))));
	let _ = UserId::new();
	Ok(())
}
