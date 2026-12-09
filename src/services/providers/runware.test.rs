use super::parse_model;

#[test]
fn parses_runware_model_entry() {
	let m = serde_json::json!({
		"id": "anthropic:claude@haiku-4.5",
		"name": "Claude Haiku 4.5"
	});

	let info = parse_model(&m).expect("entry parses");
	assert_eq!(info.id, "anthropic:claude@haiku-4.5");
	assert_eq!(info.name, "Claude Haiku 4.5");
	assert_eq!(info.context_length, None);
	assert!(info.pricing.is_none());
}

#[test]
fn context_length_is_picked_up_when_present() {
	let m = serde_json::json!({
		"id": "minimax:m3@0",
		"context_length": 200000
	});

	let info = parse_model(&m).expect("entry parses");
	assert_eq!(info.context_length, Some(200000));
}

#[test]
fn name_falls_back_to_id() {
	let m = serde_json::json!({ "id": "minimax:m3@0" });

	let info = parse_model(&m).expect("entry parses");
	assert_eq!(info.name, "minimax:m3@0");
}

#[test]
fn entry_without_id_is_skipped() {
	assert!(parse_model(&serde_json::json!({ "name": "no id" })).is_none());
}
