use super::{OpenAiAdapter, SseFrames, extract_error_message};
use crate::{
	core::models::{
		chat::conversations::MediaType, providers::keys::ProviderApiKey, settings::ZeroRetention,
	},
	services::providers as p,
};
use futures_util::StreamExt;
use std::{
	io::{BufRead, BufReader, Read, Write},
	net::TcpListener,
	time::Duration,
};

/// One request-response mock: reads the request, answers with `response`,
/// then closes. Returns the base_url to point the provider at.
fn spawn_mock(response: &'static str) -> String {
	let listener = TcpListener::bind("127.0.0.1:0").expect("mock binds");
	let addr = listener.local_addr().expect("mock addr");

	std::thread::spawn(move || {
		let (sock, _) = listener.accept().expect("mock accepts");
		let mut reader = BufReader::new(sock.try_clone().expect("clone"));
		let mut line = String::new();
		let mut content_length = 0usize;

		loop {
			reader.read_line(&mut line).expect("mock reads header");
			let header = line.trim();

			if header.is_empty() {
				break;
			}

			if let Some(v) = header.strip_prefix("content-length:") {
				content_length = v.trim().parse().expect("content-length");
			}

			line.clear();
		}

		let mut body = vec![0u8; content_length];
		reader.read_exact(&mut body).expect("mock reads body");
		let mut sock = sock;
		sock.write_all(response.as_bytes()).expect("mock writes");
	});

	format!("http://{addr}")
}

fn provider_for(base_url: String) -> OpenAiAdapter {
	OpenAiAdapter::new(base_url, &ProviderApiKey::new("test-key".to_string()))
}

fn request() -> p::ChatRequest {
	p::ChatRequest {
		model: "test-model".to_string(),
		messages: vec![p::ChatMessage::user("hi")],
		tools: vec![p::ToolDef {
			name: "get_current_time".to_string(),
			description: "returns the time".to_string(),
			parameters: serde_json::json!({ "type": "object", "properties": {} }),
		}],
		effort: None,
		zero_retention: ZeroRetention::new(false),
		session_id: None,
	}
}

async fn collect(stream: p::ProviderStream) -> Vec<p::ProviderEvent> {
	tokio::time::timeout(Duration::from_secs(5), stream.collect::<Vec<_>>())
		.await
		.expect("stream finishes within 5s")
}

#[tokio::test]
async fn streams_deltas_and_assembles_tool_calls() {
	let base_url = spawn_mock(concat!(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
		// reasoning named the OpenRouter way
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\"thinking\"}}]}\n\n",
		// content + first tool-call fragment (id and name)
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hello\",\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"get_current_time\",\"arguments\":\"\"}}]}}]}\n\n",
		// later fragment: arguments arrive split; openrouter-style comment frame between
		": OPENROUTER PROCESSING\n\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"tz\\\"\"}}]}}]}\n\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\":1}\"}}]}}]}\n\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
		"data: [DONE]\n\n",
	));

	let stream =
		p::Provider::stream_chat(&provider_for(base_url), request()).await.expect("stream starts");
	let events = collect(stream)
		.await
		.into_iter()
		.filter(|e| !matches!(e, p::ProviderEvent::ToolDelta(_))) // UI-only signal
		.collect::<Vec<_>>();

	assert_eq!(
		events,
		vec![
			p::ProviderEvent::ReasoningDelta("thinking".to_string()),
			p::ProviderEvent::Delta("Hello".to_string()),
			p::ProviderEvent::Done {
				tool_calls: vec![p::ToolCall {
					id: "call_1".to_string(),
					name: "get_current_time".to_string(),
					arguments_json: "{\"tz\":1}".to_string(),
				}],
				finish_reason: Some(p::FinishReason::ToolCalls),
				usage: None,
			},
		]
	);
}

#[tokio::test]
async fn tool_deltas_carry_the_call_as_assembled_so_far() {
	let base_url = spawn_mock(concat!(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"get_current_time\",\"arguments\":\"\"}}]}}]}\n\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"tz\\\"\"}}]}}]}\n\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\":1}\"}}]}}]}\n\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
		"data: [DONE]\n\n",
	));

	let stream =
		p::Provider::stream_chat(&provider_for(base_url), request()).await.expect("stream starts");
	let deltas = collect(stream)
		.await
		.into_iter()
		.filter_map(|e| match e {
			p::ProviderEvent::ToolDelta(call) => Some(call),
			_ => None,
		})
		.collect::<Vec<_>>();

	// The name is known from the first fragment; the arguments grow with
	// each one up to the final value.
	assert_eq!(
		deltas,
		vec![
			p::ToolCall {
				id: "call_1".to_string(),
				name: "get_current_time".to_string(),
				arguments_json: String::new(),
			},
			p::ToolCall {
				id: "call_1".to_string(),
				name: "get_current_time".to_string(),
				arguments_json: "{\"tz\"".to_string(),
			},
			p::ToolCall {
				id: "call_1".to_string(),
				name: "get_current_time".to_string(),
				arguments_json: "{\"tz\":1}".to_string(),
			},
		]
	);
}

#[tokio::test]
async fn usage_chunk_closes_the_round_with_tokens_and_cost() -> crate::Result<()> {
	let base_url = spawn_mock(concat!(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"}}]}\n\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
		// OpenRouter repeats finish_reason on the accounting frame and nests
		// cached tokens under prompt_tokens_details.
		"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3,\"prompt_tokens_details\":{\"cached_tokens\":4},\"cost\":0.00042}}\n\n",
		"data: [DONE]\n\n",
	));

	let stream =
		p::Provider::stream_chat(&provider_for(base_url), request()).await.expect("stream starts");
	let events = collect(stream).await;

	assert_eq!(
		events,
		vec![
			p::ProviderEvent::Delta("Hi".to_string()),
			p::ProviderEvent::Done {
				tool_calls: Vec::new(),
				finish_reason: Some(p::FinishReason::Stop),
				usage: Some(p::Usage {
					prompt_tokens: crate::core::models::usage::PromptTokens::new(12),
					completion_tokens: crate::core::models::usage::CompletionTokens::new(3),
					cached_tokens: Some(crate::core::models::usage::CachedTokens::new(4)),
					cost: Some(crate::core::models::usage::CostUsd::try_new(0.00042)?),
				}),
			},
		]
	);
	Ok(())
}

#[tokio::test]
async fn stream_without_usage_closes_on_done_marker() {
	let base_url = spawn_mock(concat!(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"finish_reason\":\"stop\"}]}\n\n",
		"data: [DONE]\n\n",
	));

	let stream =
		p::Provider::stream_chat(&provider_for(base_url), request()).await.expect("stream starts");
	let events = collect(stream).await;

	assert_eq!(
		events,
		vec![
			p::ProviderEvent::Delta("Hi".to_string()),
			p::ProviderEvent::Done {
				tool_calls: Vec::new(),
				finish_reason: Some(p::FinishReason::Stop),
				usage: None,
			},
		]
	);
}

#[tokio::test]
async fn error_frame_is_terminal() {
	let base_url = spawn_mock(concat!(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"}}]}\n\n",
		"data: {\"error\":{\"message\":\"rate limited\"}}\n\n",
		"data: [DONE]\n\n",
	));

	let stream =
		p::Provider::stream_chat(&provider_for(base_url), request()).await.expect("stream starts");
	let events = collect(stream).await;

	assert_eq!(
		events,
		vec![
			p::ProviderEvent::Delta("partial".to_string()),
			p::ProviderEvent::Error("rate limited".to_string()),
		]
	);
}

#[tokio::test]
async fn http_error_carries_the_body() {
	let base_url = spawn_mock(
		"HTTP/1.1 401 Unauthorized\r\ncontent-length: 19\r\nconnection: close\r\n\r\n{\"error\":\"bad key\"}",
	);

	let Err(err) = p::Provider::stream_chat(&provider_for(base_url), request()).await else {
		panic!("401 should be an error");
	};

	assert!(err.to_string().contains("401"), "{err}");
	assert!(err.to_string().contains("bad key"), "{err}");
}

#[test]
fn extracts_the_message_from_the_error_envelope() {
	// Z.ai-style envelope: the message this whole path exists for.
	assert_eq!(
		extract_error_message(
			"{\"message\":\"This model always thinks and does not support disabling thinking; \
			 please use reasoning_effort: low, high, or max.\",\"type\":\"invalid_request_error\"}"
		),
		"This model always thinks and does not support disabling thinking; \
		 please use reasoning_effort: low, high, or max."
	);
	// OpenAI-style envelope.
	assert_eq!(extract_error_message("{\"error\":{\"message\":\"rate limited\"}}"), "rate limited");
	// Plain text and unknown shapes fall back to the raw body.
	assert_eq!(extract_error_message("gateway timeout"), "gateway timeout");
	assert_eq!(extract_error_message("{\"error\":\"bad key\"}"), "{\"error\":\"bad key\"}");
	// Oversized bodies are truncated to keep them displayable.
	let long = "x".repeat(500);
	assert!(extract_error_message(&long).chars().count() == 301);
}

#[test]
fn frame_split_survives_a_character_cut_across_chunks() {
	let body = "data: {\"choices\":[{\"delta\":{\"content\":\"héllo 👋\"}}]}\n\n".as_bytes();
	// cut inside the four-byte emoji
	let cut = body.windows(4).position(|w| w == "👋".as_bytes()).expect("emoji") + 2;
	let mut frames = SseFrames::default();

	assert!(frames.push(&body[..cut]).is_empty(), "incomplete frame stays buffered");
	assert_eq!(
		frames.push(&body[cut..]),
		vec!["data: {\"choices\":[{\"delta\":{\"content\":\"héllo 👋\"}}]}"]
	);
	assert!(frames.finish().is_empty(), "nothing left after the terminator");
}

#[test]
fn frames_split_on_crlf_and_without_a_final_blank_line() {
	let mut frames = SseFrames::default();

	assert_eq!(frames.push(b"data: a\r\n\r\ndata: b"), vec!["data: a"]);
	assert_eq!(frames.finish(), vec!["data: b"]);
	assert!(frames.finish().is_empty());
}

#[tokio::test]
async fn crlf_stream_without_a_final_blank_line_is_parsed() {
	let base_url = spawn_mock(concat!(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hello 👋\"}}]}\r\n\r\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}",
	));

	let stream =
		p::Provider::stream_chat(&provider_for(base_url), request()).await.expect("stream starts");
	let events = collect(stream).await;

	assert_eq!(
		events,
		vec![
			p::ProviderEvent::Delta("Hello 👋".to_string()),
			p::ProviderEvent::Done {
				tool_calls: Vec::new(),
				finish_reason: Some(p::FinishReason::Stop),
				usage: None,
			},
		]
	);
}

#[tokio::test]
async fn data_line_without_a_space_is_parsed() {
	let base_url = spawn_mock(concat!(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
		"data:{\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"finish_reason\":\"stop\"}]}\n\n",
		"data: [DONE]\n\n",
	));

	let stream =
		p::Provider::stream_chat(&provider_for(base_url), request()).await.expect("stream starts");
	let events = collect(stream).await;

	assert_eq!(
		events,
		vec![
			p::ProviderEvent::Delta("Hi".to_string()),
			p::ProviderEvent::Done {
				tool_calls: Vec::new(),
				finish_reason: Some(p::FinishReason::Stop),
				usage: None,
			},
		]
	);
}

#[test]
fn multimodal_user_message_emits_openai_content_parts() {
	let m = p::ChatMessage {
		role: p::ChatRole::User,
		content: p::ChatContent::Multimodal(vec![
			p::ChatPart::Text("look at this".to_string()),
			p::ChatPart::Image {
				media_type: MediaType::Jpeg,
				data: "QUJD".to_string(),
			},
		]),
		tool_call_id: None,
		tool_calls: Vec::new(),
	};

	let body = super::message_body(&m).expect("user body");

	assert_eq!(
		body,
		serde_json::json!({
			"role": "user",
			"content": [
				{ "type": "text", "text": "look at this" },
				{
					"type": "image_url",
					"image_url": { "url": "data:image/jpeg;base64,QUJD" },
				},
			],
		})
	);
}

#[test]
fn multimodal_content_on_a_non_user_message_is_an_error() {
	let m = p::ChatMessage {
		role: p::ChatRole::Assistant,
		content: p::ChatContent::Multimodal(vec![p::ChatPart::Text("x".to_string())]),
		tool_call_id: None,
		tool_calls: Vec::new(),
	};

	assert!(super::message_body(&m).is_err());
}

#[tokio::test]
async fn list_models_parses_the_standard_shape() {
	let base_url = spawn_mock(concat!(
		"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n",
		"{\"data\":[{\"id\":\"model-a\",\"object\":\"model\"},{\"id\":\"model-b\"}]}",
	));

	let models = provider_for(base_url).list_models().await.expect("models parse");

	assert_eq!(
		models,
		vec![
			p::ModelInfo {
				id: "model-a".to_string(),
				name: "model-a".to_string(),
				context_length: None,
				pricing: None,
			},
			p::ModelInfo {
				id: "model-b".to_string(),
				name: "model-b".to_string(),
				context_length: None,
				pricing: None,
			},
		]
	);
}

#[tokio::test]
async fn view_image_tool_result_serializes_as_content_parts() {
	let tool_message = p::ChatMessage {
		role: p::ChatRole::Tool,
		content: p::ChatContent::Multimodal(vec![
			p::ChatPart::Text("image loaded: attachments/x.jpg (image/jpeg)".to_string()),
			p::ChatPart::Image {
				media_type: MediaType::Jpeg,
				data: "aGVsbG8".to_string(),
			},
		]),
		tool_call_id: Some("call_1".to_string()),
		tool_calls: Vec::new(),
	};

	let body = super::message_body(&tool_message).expect("tool message serializes");
	assert_eq!(body["role"], "tool");
	assert_eq!(body["tool_call_id"], "call_1");
	let parts = body["content"].as_array().expect("part array");
	assert_eq!(parts[0]["type"], "text");
	assert_eq!(parts[0]["text"], "image loaded: attachments/x.jpg (image/jpeg)");
	assert_eq!(parts[1]["type"], "image_url");
	assert_eq!(parts[1]["image_url"]["url"], "data:image/jpeg;base64,aGVsbG8");
}
