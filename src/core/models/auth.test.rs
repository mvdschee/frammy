use crate::core::models::auth::Email;

/// The log form: the first two characters of the local part, the last two of
/// the domain before its first dot. Enough to tell accounts apart, never
/// enough to read the address back.
#[test]
fn redacted_keeps_first_two_local_and_last_two_domain_chars() {
	let email: Email = "marc@example.org".parse().unwrap();
	assert_eq!(email.redacted(), "ma***@***le.org");
}

#[test]
fn redacted_leaves_short_local_part_readable() {
	let email: Email = "j@example.com".parse().unwrap();
	assert_eq!(email.redacted(), "j***@***le.com");
}

#[test]
fn redacted_keeps_whole_domain_sld_when_short() {
	let email: Email = "sam@ab.co".parse().unwrap();
	assert_eq!(email.redacted(), "sa***@***ab.co");
}
