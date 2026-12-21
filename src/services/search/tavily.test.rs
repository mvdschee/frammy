use super::truncate;

#[test]
fn truncates_on_char_boundary() {
	let (out, cut) = truncate("héllo wörld", 5);
	assert_eq!(out, "héllo");
	assert!(cut);
}

#[test]
fn leaves_short_text_alone() {
	let (out, cut) = truncate("short", 50);
	assert_eq!(out, "short");
	assert!(!cut);
}
