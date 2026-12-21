use super::{chat_headers, parse_model};
use crate::{
	core::models::{chat::conversations::ConversationId, settings::ZeroRetention},
	services::providers as p,
};

#[test]
fn sends_the_session_header_when_the_request_carries_one() {
	let request = p::ChatRequest {
		model: "m".to_string(),
		messages: Vec::new(),
		tools: Vec::new(),
		effort: None,
		zero_retention: ZeroRetention::new(false),
		session_id: Some("abc".to_string()),
	};

	assert_eq!(
		chat_headers(&request),
		vec![("CommandCode-Session-Id".to_string(), "abc".to_string())]
	);
}

#[test]
fn sends_no_session_header_without_one() {
	let request = p::ChatRequest {
		model: "m".to_string(),
		messages: Vec::new(),
		tools: Vec::new(),
		effort: None,
		zero_retention: ZeroRetention::new(false),
		session_id: None,
	};

	assert!(chat_headers(&request).is_empty());
}

#[test]
fn session_id_is_a_stable_hash_of_the_conversation_id() {
	let id = ConversationId::parse("7b0e2f5a-1111-4c22-9b33-4d4e5f6a7b8c").expect("parses");

	let first = p::session_id(&id);

	assert_eq!(first, p::session_id(&id), "same conversation, same session id");
	assert_eq!(first.len(), 32);
	assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
	assert_ne!(first, id.to_string(), "the internal id does not go on the wire");
}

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
