use super::parse_model;

#[test]
fn parses_openrouter_model_entry() {
	let m = serde_json::json!({
		"id": "openai/gpt-4o-mini",
		"name": "GPT-4o mini",
		"context_length": 128000,
		"pricing": {
			"prompt": "0.00000015",
			"completion": "0.0000006",
			"input_cache_read": "0.000000075",
			"input_cache_write": "0.00000015"
		}
	});

	let info = parse_model(&m).expect("entry parses");
	assert_eq!(info.id, "openai/gpt-4o-mini");
	assert_eq!(info.name, "GPT-4o mini");
	assert_eq!(info.context_length, Some(128000));
	let pricing = info.pricing.expect("pricing");
	assert!((pricing.prompt - 0.15).abs() < 1e-9);
	assert!((pricing.completion - 0.6).abs() < 1e-9);
	assert_eq!(pricing.cache_read, Some(0.075));
	assert_eq!(pricing.cache_write, Some(0.15));
}

#[test]
fn free_model_has_no_pricing() {
	let m = serde_json::json!({
		"id": "free/model",
		"name": "Free model",
		"pricing": { "prompt": "0", "completion": "0" }
	});

	let info = parse_model(&m).expect("entry parses");
	assert!(info.pricing.is_none());
}

#[test]
fn entry_without_id_is_skipped() {
	assert!(parse_model(&serde_json::json!({ "name": "no id" })).is_none());
}
