use super::parse_model;

#[test]
fn parses_chat_completions_model_entry() {
	let m = serde_json::json!({
		"id": "deepseek/deepseek-v4-flash",
		"name": "DeepSeek V4 Flash (latest)",
		"context_length": 1000000,
		"supported_endpoints": ["/chat/completions", "/responses", "/messages"]
	});

	let info = parse_model(&m).expect("entry parses");
	assert_eq!(info.id, "deepseek/deepseek-v4-flash");
	assert_eq!(info.name, "DeepSeek V4 Flash (latest)");
	assert_eq!(info.context_length, Some(1000000));
	assert!(info.pricing.is_none());
}

#[test]
fn messages_only_model_is_skipped() {
	let m = serde_json::json!({
		"id": "claude-sonnet-4-6",
		"name": "Claude Sonnet 4.6",
		"context_length": 1000000,
		"supported_endpoints": ["/messages"]
	});

	assert!(parse_model(&m).is_none());
}

#[test]
fn missing_endpoints_is_skipped() {
	let m = serde_json::json!({
		"id": "some/model",
		"name": "Some model",
		"context_length": 1000000
	});

	assert!(parse_model(&m).is_none());
}

#[test]
fn entry_without_id_is_skipped() {
	assert!(parse_model(&serde_json::json!({ "name": "no id" })).is_none());
}
