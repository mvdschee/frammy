use super::{RunwareProvider, parse_model};
use crate::{
	Error, ProviderError,
	core::models::{providers::keys::ProviderApiKey, settings::ZeroRetention},
	services::providers::{self as p, adapters::OpenAiAdapter},
};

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

#[tokio::test]
async fn zero_retention_is_rejected_before_any_network_request() {
	let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
	listener.set_nonblocking(true).expect("nonblocking");
	let url = format!("http://{}", listener.local_addr().expect("addr"));
	let provider = RunwareProvider {
		inner: OpenAiAdapter::new(url, &ProviderApiKey::new("test-key".to_string())),
	};
	let request = p::ChatRequest {
		model: "m".to_string(),
		messages: vec![p::ChatMessage::user("hi")],
		tools: Vec::new(),
		effort: None,
		zero_retention: ZeroRetention::new(true),
		session_id: None,
	};

	match p::Provider::stream_chat(&provider, request).await {
		Err(Error::Provider(ProviderError::ZeroRetentionUnsupported)) => {},
		Err(other) => panic!("expected typed zero-retention refusal, got {other}"),
		Ok(_) => panic!("expected zero-retention refusal, got a stream"),
	}

	match listener.accept() {
		Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {},
		Ok(_) => panic!("Runware made a network request while zero retention was enabled"),
		Err(e) => panic!("accept check failed: {e}"),
	}
}
