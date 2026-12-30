use super::*;

#[test]
fn bash_command_must_not_be_empty() {
	assert!(BashCommand::try_new("").is_err());
	assert!(BashCommand::try_new("   \n\t").is_err());
	assert!(BashCommand::try_new("ls").is_ok());
}

#[test]
fn bash_command_is_capped() {
	let oversized = "a".repeat(17 * 1024);
	assert!(BashCommand::try_new(&oversized).is_err());
	let exact = "a".repeat(16 * 1024);
	assert!(BashCommand::try_new(&exact).is_ok());
}

#[test]
fn bash_timeout_is_bounded() {
	assert!(BashTimeout::try_new(0).is_err());
	assert!(BashTimeout::try_new(TIMEOUT_MAX_SECS + 1).is_err());
	assert!(BashTimeout::try_new(1).is_ok());
	assert!(BashTimeout::try_new(TIMEOUT_MAX_SECS).is_ok());
	assert_eq!(BashTimeout::default().duration(), Duration::from_secs(TIMEOUT_DEFAULT_SECS));
}
