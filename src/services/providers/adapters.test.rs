use super::{
	ERROR_BODY_MAX_BYTES, OpenAiAdapter, SseFrames, StreamLimits, classify_http_status,
	read_body_bounded, read_error_body, stream_sse_with_limits,
};
use crate::{
	Error, ProviderError,
	core::models::{
		chat::conversations::MediaType, providers::keys::ProviderApiKey, settings::ZeroRetention,
	},
	services::providers as p,
};
use futures_util::StreamExt;
use std::{
	io::{BufRead, BufReader, Read, Write},
	net::TcpListener,
	sync::{Arc, Mutex},
	time::Duration,
};

/// One request-response mock: reads the request, answers with `response`,
/// then closes. Returns the base_url to point the provider at.
fn spawn_mock(response: impl Into<String>) -> String {
	let listener = TcpListener::bind("127.0.0.1:0").expect("mock binds");
	let addr = listener.local_addr().expect("mock addr");
	let response = response.into();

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

/// A mock that sends headers (and optional fixed bytes) and then keeps the
/// socket open so the stream stalls.
fn spawn_stalled_sse(prefix: &str) -> String {
	let listener = TcpListener::bind("127.0.0.1:0").expect("mock binds");
	let addr = listener.local_addr().expect("mock addr");
	let prefix = prefix.to_owned();

	std::thread::spawn(move || {
		let (mut sock, _) = listener.accept().expect("mock accepts");
		let mut reader = BufReader::new(sock.try_clone().expect("clone"));
		let mut line = String::new();
		loop {
			reader.read_line(&mut line).expect("mock reads header");
			if line.trim().is_empty() {
				break;
			}
			line.clear();
		}
		let _ = sock.write_all(prefix.as_bytes());
		let _ = sock.flush();
		std::thread::sleep(Duration::from_millis(500));
	});

	format!("http://{addr}")
}

/// One raw GET to a mock URL, returning the response for the SSE reader.
async fn raw_response(base_url: &str) -> reqwest::Response {
	reqwest::Client::new().get(format!("{base_url}/stream")).send().await.expect("mock response")
}

/// Drives `stream_sse_with_limits` to completion and collects the events.
async fn stream_events(response: reqwest::Response, limits: StreamLimits) -> Vec<p::ProviderEvent> {
	let (tx, mut rx) = tokio::sync::mpsc::channel(16);
	let collector = tokio::spawn(async move {
		let mut events = Vec::new();
		while let Some(event) = rx.recv().await {
			events.push(event);
		}
		events
	});
	stream_sse_with_limits(response, false, limits, tx).await;
	collector.await.expect("collector joins")
}

#[derive(Clone)]
struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl Write for CaptureWriter {
	fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
		self.0.lock().expect("capture lock").extend_from_slice(buf);
		Ok(buf.len())
	}

	fn flush(&mut self) -> std::io::Result<()> {
		Ok(())
	}
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
	type Writer = CaptureWriter;

	fn make_writer(&'a self) -> Self::Writer {
		self.clone()
	}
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

	// Bounded metadata only: index, id and the name known so far; the
	// arguments never travel in a `ToolDelta` snapshot.
	assert_eq!(
		deltas,
		vec![
			p::ToolCallDelta {
				index: 0,
				id: Some("call_1".to_string()),
				name: "get_current_time".to_string(),
			},
			p::ToolCallDelta {
				index: 0,
				id: Some("call_1".to_string()),
				name: "get_current_time".to_string(),
			},
			p::ToolCallDelta {
				index: 0,
				id: Some("call_1".to_string()),
				name: "get_current_time".to_string(),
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
		"data: {\"error\":{\"message\":\"rate limited s3cr3t\",\"code\":429}}\n\n",
		"data: [DONE]\n\n",
	));

	let stream =
		p::Provider::stream_chat(&provider_for(base_url), request()).await.expect("stream starts");
	let events = collect(stream).await;

	assert_eq!(
		events,
		vec![
			p::ProviderEvent::Delta("partial".to_string()),
			p::ProviderEvent::Error(ProviderError::RateLimit),
		]
	);
}

#[tokio::test]
async fn http_error_is_typed_and_never_carries_the_provider_body() {
	let secret = "sk-synthetic-secret-123";
	let body = format!("{{\"error\":\"bad key {secret}\"}}");
	let response = format!(
		"HTTP/1.1 401 Unauthorized\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
		body.len()
	);
	let base_url = spawn_mock(response);

	let Err(err) = p::Provider::stream_chat(&provider_for(base_url), request()).await else {
		panic!("401 should be an error");
	};
	assert!(matches!(err, Error::Provider(ProviderError::Authentication)), "{err:?}");
	assert!(!err.to_string().contains(secret));
	assert!(!format!("{err:?}").contains(secret));
}

#[tokio::test]
async fn provider_error_logs_never_include_the_raw_body() {
	let secret = "sk-log-secret-789";
	let body = format!("{{\"error\":\"bad key {secret}\"}}");
	let response = format!(
		"HTTP/1.1 429 Too Many Requests\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
		body.len()
	);
	let base_url = spawn_mock(response);
	let logs = Arc::new(Mutex::new(Vec::new()));
	let subscriber = tracing_subscriber::fmt()
		.with_writer(CaptureWriter(logs.clone()))
		.with_max_level(tracing::Level::TRACE)
		.finish();
	let _guard = tracing::subscriber::set_default(subscriber);
	let Err(err) = p::Provider::stream_chat(&provider_for(base_url), request()).await else {
		panic!("expected a rate-limit error");
	};
	assert!(matches!(err, Error::Provider(ProviderError::RateLimit)));
	let logs_text =
		String::from_utf8(logs.lock().expect("capture lock").clone()).unwrap_or_default();
	assert!(!logs_text.contains(secret), "log leaked the provider body: {logs_text}");
	assert!(
		logs_text.contains("provider chat completions error response"),
		"log capture did not see the adapter log: {logs_text}"
	);
	assert!(!err.to_string().contains(secret));
}

#[tokio::test]
async fn classify_http_status_maps_safe_failure_classes() {
	use reqwest::StatusCode;
	let zdr = b"{\"error\":{\"message\":\"No endpoints found matching your data policy\"}}";
	assert_eq!(
		classify_http_status(StatusCode::UNAUTHORIZED, false, b"secret"),
		ProviderError::Authentication
	);
	assert_eq!(
		classify_http_status(StatusCode::FORBIDDEN, false, b"secret"),
		ProviderError::Authentication
	);
	assert_eq!(
		classify_http_status(StatusCode::TOO_MANY_REQUESTS, false, b"secret"),
		ProviderError::RateLimit
	);
	assert_eq!(
		classify_http_status(StatusCode::GATEWAY_TIMEOUT, false, b"secret"),
		ProviderError::Timeout
	);
	assert_eq!(
		classify_http_status(StatusCode::BAD_REQUEST, false, b"secret"),
		ProviderError::InvalidRequest
	);
	assert_eq!(
		classify_http_status(StatusCode::INTERNAL_SERVER_ERROR, false, b"secret"),
		ProviderError::InvalidResponse
	);
	// The zero-retention wording only classifies when the request asked for
	// zero retention; the body text is never surfaced.
	assert_eq!(
		classify_http_status(StatusCode::NOT_FOUND, true, zdr),
		ProviderError::ZeroRetentionUnsupported
	);
	assert_eq!(
		classify_http_status(StatusCode::NOT_FOUND, false, zdr),
		ProviderError::InvalidRequest
	);
}

#[test]
fn frame_split_survives_a_character_cut_across_chunks() {
	let body = "data: {\"choices\":[{\"delta\":{\"content\":\"héllo 👋\"}}]}\n\n".as_bytes();
	// cut inside the four-byte emoji
	let cut = body.windows(4).position(|w| w == "👋".as_bytes()).expect("emoji") + 2;
	let mut frames = SseFrames::default();

	assert!(frames.push(&body[..cut]).expect("push").is_empty(), "incomplete frame stays buffered");
	assert_eq!(
		frames.push(&body[cut..]).expect("push"),
		vec!["data: {\"choices\":[{\"delta\":{\"content\":\"héllo 👋\"}}]}"]
	);
	assert!(frames.finish().expect("finish").is_empty(), "nothing left after the terminator");
}

#[test]
fn frames_split_on_crlf_and_without_a_final_blank_line() {
	let mut frames = SseFrames::default();

	assert_eq!(frames.push(b"data: a\r\n\r\ndata: b").expect("push"), vec!["data: a"]);
	assert_eq!(frames.finish().expect("finish"), vec!["data: b"]);
	assert!(frames.finish().expect("finish").is_empty());
}

#[test]
fn frames_reject_unterminated_and_oversized_frames() {
	let mut frames = SseFrames::with_limit(16);
	assert!(matches!(
		frames.push(b"01234567890123456789"),
		Err(Error::Provider(ProviderError::ResponseLimitExceeded))
	));
	let mut frames = SseFrames::with_limit(8);
	assert!(matches!(
		frames.push(b"data: 123456789\n\n"),
		Err(Error::Provider(ProviderError::ResponseLimitExceeded))
	));
	// a multi-frame chunk still parses when each frame is within the limit
	let mut frames = SseFrames::with_limit(8);
	assert_eq!(frames.push(b"data: a\n\ndata: b\n\n").expect("push"), vec!["data: a", "data: b"]);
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
async fn view_image_tool_result_images_move_to_a_following_user_message() {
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

	let body = super::wire_messages(&[tool_message]).expect("messages serialize");
	assert_eq!(body.len(), 2);
	assert_eq!(body[0]["role"], "tool");
	assert_eq!(body[0]["tool_call_id"], "call_1");
	assert_eq!(body[0]["content"], "image loaded: attachments/x.jpg (image/jpeg)");
	assert_eq!(body[1]["role"], "user");
	let parts = body[1]["content"].as_array().expect("part array");
	assert_eq!(parts[0]["type"], "text");
	assert_eq!(parts[0]["text"], "Image result of tool call call_1");
	assert_eq!(parts[1]["type"], "image_url");
	assert_eq!(parts[1]["image_url"]["url"], "data:image/jpeg;base64,aGVsbG8");
}

#[tokio::test]
async fn consecutive_tool_result_images_share_one_user_message() {
	let image = |data: &str| p::ChatPart::Image {
		media_type: MediaType::Jpeg,
		data: data.to_string(),
	};
	let tool_message = |id: &str| p::ChatMessage {
		role: p::ChatRole::Tool,
		content: p::ChatContent::Multimodal(vec![
			p::ChatPart::Text(format!("image loaded: {id}")),
			image("aGVsbG8"),
		]),
		tool_call_id: Some(id.to_string()),
		tool_calls: Vec::new(),
	};
	let text_tool_message = p::ChatMessage {
		role: p::ChatRole::Tool,
		content: p::ChatContent::Text("plain result".to_string()),
		tool_call_id: Some("call_2".to_string()),
		tool_calls: Vec::new(),
	};

	let body = super::wire_messages(&[
		tool_message("call_0"),
		tool_message("call_1"),
		text_tool_message,
	])
	.expect("messages serialize");
	assert_eq!(body.len(), 4);
	assert_eq!(body[0]["role"], "tool");
	assert_eq!(body[1]["role"], "tool");
	assert_eq!(body[2]["role"], "user");
	let parts = body[2]["content"].as_array().expect("part array");
	assert_eq!(parts.len(), 4);
	assert_eq!(parts[0]["text"], "Image result of tool call call_0");
	assert_eq!(parts[2]["text"], "Image result of tool call call_1");
	assert_eq!(body[3]["role"], "tool");
	assert_eq!(body[3]["content"], "plain result");
}

fn chunked_sse_response(chunks: &[&str]) -> String {
	let mut out = String::from(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n",
	);
	for chunk in chunks {
		out.push_str(&format!("{:x}\r\n{chunk}\r\n", chunk.len()));
	}
	out.push_str("0\r\n\r\n");
	out
}

fn sse_response(body: &str) -> String {
	format!(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
		body.len()
	)
}

#[tokio::test]
async fn chunked_sse_stream_is_parsed() {
	let base_url = spawn_mock(chunked_sse_response(&[
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"}}]}\n\n",
		"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
	]));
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
async fn stalled_stream_times_out() {
	let base_url = spawn_stalled_sse(
		"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
	);
	let response = raw_response(&base_url).await;
	let limits = StreamLimits {
		idle: Duration::from_millis(30),
		total: Duration::from_secs(5),
		..StreamLimits::default()
	};
	let events = stream_events(response, limits).await;
	assert_eq!(events, vec![p::ProviderEvent::Error(ProviderError::Timeout)]);
}

#[tokio::test]
async fn oversized_stream_bytes_are_rejected() {
	let base_url = spawn_mock(sse_response(&"x".repeat(100)));
	let response = raw_response(&base_url).await;
	let limits = StreamLimits {
		max_stream_bytes: 32,
		..StreamLimits::default()
	};
	let events = stream_events(response, limits).await;
	assert_eq!(events, vec![p::ProviderEvent::Error(ProviderError::ResponseLimitExceeded)]);
}

#[tokio::test]
async fn unterminated_stream_frame_is_rejected() {
	let base_url = spawn_mock(sse_response("data: 0123456789abcdef0123456789abcdef"));
	let response = raw_response(&base_url).await;
	let limits = StreamLimits {
		max_frame_bytes: 16,
		..StreamLimits::default()
	};
	let events = stream_events(response, limits).await;
	assert_eq!(events, vec![p::ProviderEvent::Error(ProviderError::ResponseLimitExceeded)]);
}

#[tokio::test]
async fn json_body_reads_are_bounded() {
	// Declared content-length over the cap fails before reading.
	let base_url = spawn_mock(
		"HTTP/1.1 200 OK\r\ncontent-length: 20\r\nconnection: close\r\n\r\n01234567890123456789",
	);
	let response = raw_response(&base_url).await;
	let err = read_body_bounded(response, 10).await.expect_err("over limit");
	assert!(matches!(err, Error::Provider(ProviderError::ResponseLimitExceeded)));

	// A streamed body without content-length still stops at the cap.
	let base_url = spawn_mock("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n01234567890123456789");
	let response = raw_response(&base_url).await;
	let err = read_body_bounded(response, 10).await.expect_err("over limit");
	assert!(matches!(err, Error::Provider(ProviderError::ResponseLimitExceeded)));

	// Error-body classification reads only a bounded prefix.
	let long = "x".repeat(ERROR_BODY_MAX_BYTES + 100);
	let base_url = spawn_mock({
		let mut response =
			String::from("HTTP/1.1 500 Internal Server Error\r\nconnection: close\r\n\r\n");
		response.push_str(&long);
		response
	});
	let response = raw_response(&base_url).await;
	assert_eq!(read_error_body(response).await.len(), ERROR_BODY_MAX_BYTES);
}

#[tokio::test]
async fn u64_max_tool_index_is_rejected_without_allocation() {
	let body = "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":18446744073709551615,\"function\":{\"name\":\"x\",\"arguments\":\"{}\"}}]}}]}\n\n";
	let base_url = spawn_mock(sse_response(body));
	let response = raw_response(&base_url).await;
	let events = stream_events(response, StreamLimits::default()).await;
	assert_eq!(events, vec![p::ProviderEvent::Error(ProviderError::ResponseLimitExceeded)]);
}

#[tokio::test]
async fn tool_call_count_id_name_and_argument_bounds_are_enforced() {
	// Index at/over the count cap.
	let base_url = spawn_mock(sse_response(
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":2,\"function\":{\"name\":\"x\",\"arguments\":\"{}\"}}]}}]}\n\n",
	));
	let response = raw_response(&base_url).await;
	let limits = StreamLimits {
		max_tool_calls: 2,
		..StreamLimits::default()
	};
	let events = stream_events(response, limits).await;
	assert_eq!(events, vec![p::ProviderEvent::Error(ProviderError::ResponseLimitExceeded)]);

	// Overlong id.
	let base_url = spawn_mock(sse_response(
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"id-too-long\",\"function\":{\"name\":\"x\",\"arguments\":\"{}\"}}]}}]}\n\n",
	));
	let response = raw_response(&base_url).await;
	let limits = StreamLimits {
		max_tool_call_id_bytes: 4,
		..StreamLimits::default()
	};
	let events = stream_events(response, limits).await;
	assert_eq!(events, vec![p::ProviderEvent::Error(ProviderError::ResponseLimitExceeded)]);

	// Overlong name.
	let base_url = spawn_mock(sse_response(
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"long-name\"}}]}}]}\n\n",
	));
	let response = raw_response(&base_url).await;
	let limits = StreamLimits {
		max_tool_call_name_bytes: 4,
		..StreamLimits::default()
	};
	let events = stream_events(response, limits).await;
	assert_eq!(events, vec![p::ProviderEvent::Error(ProviderError::ResponseLimitExceeded)]);

	// Overlong accumulated arguments.
	let base_url = spawn_mock(sse_response(
		"data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"123456789\"}}]}}]}\n\n",
	));
	let response = raw_response(&base_url).await;
	let limits = StreamLimits {
		max_tool_call_arguments_bytes: 8,
		..StreamLimits::default()
	};
	let events = stream_events(response, limits).await;
	assert_eq!(events, vec![p::ProviderEvent::Error(ProviderError::ResponseLimitExceeded)]);
}

#[tokio::test]
async fn reply_and_reasoning_accumulation_is_bounded() {
	for field in ["content", "reasoning"] {
		let body = format!(
			"data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"{field}\":\"abcdef\"}}}}]}}\n\n"
		);
		let base_url = spawn_mock(sse_response(&body));
		let response = raw_response(&base_url).await;
		let limits = StreamLimits {
			max_text_bytes: 5,
			..StreamLimits::default()
		};
		let events = stream_events(response, limits).await;
		assert_eq!(
			events,
			vec![p::ProviderEvent::Error(ProviderError::ResponseLimitExceeded)],
			"field {field}"
		);
	}
}

#[tokio::test]
async fn list_models_rejects_too_many_entries_and_bounds_fields() {
	let entries: Vec<String> =
		(0..=super::MAX_MODEL_ENTRIES + 1).map(|i| format!("{{\"id\":\"model-{i}\"}}")).collect();
	let body = format!("{{\"data\":[{}]}}", entries.join(","));
	let response = format!(
		"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
		body.len()
	);
	let base_url = spawn_mock(response);
	let err = provider_for(base_url).list_models().await.expect_err("too many entries");
	assert!(matches!(err, Error::Provider(ProviderError::ResponseLimitExceeded)));

	// Overlong ids are skipped and names are clipped.
	let long_id = "i".repeat(201);
	let body = format!("{{\"data\":[{{\"id\":\"ok\"}},{{\"id\":\"{long_id}\"}}]}}");
	let response = format!(
		"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
		body.len()
	);
	let base_url = spawn_mock(response);
	let adapter = OpenAiAdapter::new(base_url, &ProviderApiKey::new(String::new()))
		.with_model_parser(|m| {
			let id = m["id"].as_str()?.to_string();
			Some(p::ModelInfo {
				id,
				name: "n".repeat(300),
				context_length: None,
				pricing: None,
			})
		});
	let models = adapter.list_models().await.expect("models parse");
	assert_eq!(models.len(), 1);
	assert_eq!(models[0].id, "ok");
	assert_eq!(models[0].name.chars().count(), super::MODEL_NAME_MAX_CHARS);
}
