use super::{
	DESCRIPTION_MAX_CHARS, ProjectDescription, ProjectInstruction, ProjectTitle,
	UpdateProjectPayload,
};
use crate::{Error, Result};

#[test]
fn project_fields_validate_their_bounds() -> Result<()> {
	assert_eq!(ProjectTitle::try_new("  Voorra  ")?.to_string(), "Voorra");
	assert!(matches!(ProjectTitle::try_new(""), Err(Error::Project(_))));
	let long = "x".repeat(61);
	assert!(matches!(ProjectTitle::try_new(&long), Err(Error::Project(_))));

	assert_eq!(ProjectDescription::try_new(" app ")?.to_string(), "app");
	assert!(matches!(ProjectDescription::try_new("  "), Err(Error::Project(_))));
	let long = "x".repeat(DESCRIPTION_MAX_CHARS + 1);
	assert!(matches!(ProjectDescription::try_new(&long), Err(Error::Project(_))));

	assert_eq!(ProjectInstruction::try_new(" use rust ")?.to_string(), "use rust");
	assert!(matches!(ProjectInstruction::try_new(""), Err(Error::Project(_))));
	let long = "x".repeat(crate::core::models::user_settings::INSTRUCTION_MAX_CHARS + 1);
	assert!(matches!(ProjectInstruction::try_new(&long), Err(Error::Project(_))));
	Ok(())
}

#[test]
fn project_update_double_options_clear_and_leave_unchanged() -> Result<()> {
	// absent fields stay unchanged
	let parsed: UpdateProjectPayload =
		serde_json::from_str(r#"{"title":"Kept"}"#).map_err(|e| Error::Project(e.to_string()))?;
	assert!(parsed.description.is_none());
	assert!(parsed.instruction.is_none());

	// null and blank clear
	let parsed: UpdateProjectPayload =
		serde_json::from_str(r#"{"description":null,"instruction":""}"#)
			.map_err(|e| Error::Project(e.to_string()))?;
	assert!(matches!(parsed.description, Some(None)));
	assert!(matches!(parsed.instruction, Some(None)));

	// values set
	let parsed: UpdateProjectPayload =
		serde_json::from_str(r#"{"description":" short ","instruction":" rules "}"#)
			.map_err(|e| Error::Project(e.to_string()))?;
	assert_eq!(parsed.description.unwrap().unwrap().to_string(), "short");
	assert_eq!(parsed.instruction.unwrap().unwrap().to_string(), "rules");
	Ok(())
}
