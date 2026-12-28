//! OpenAI-compatible chat completion adapter for provider APIs.

use crate::{
	Error, ProviderError, Result,
	core::models::{
		providers::keys::ProviderApiKey,
		settings::MODEL_ID_MAX_CHARS,
		usage::{CachedTokens, CompletionTokens, CostUsd, PromptTokens},
	},
	services::providers as p,
	utils::json_error_location,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{
	sync::LazyLock,
	time::{Duration, Instant},
};
use tokio::time;
use tokio_stream::wrappers::ReceiverStream;

/// Upper bound on connecting to a provider.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound on waiting for response headers before a stream starts.
/// Generous for background jobs: a local model prefilling a memory or
/// compaction prompt can take minutes before it answers.
const RESPONSE_HEADER_TIMEOUT: Duration = Duration::from_secs(300);
/// Idle bound on one stream: no bytes for this long ends it. Same margin as
/// the header wait, for servers that answer headers before thinking.
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Hard wall-clock bound on one stream.
const STREAM_TOTAL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Total time bound for one non-stream JSON request/response.
const JSON_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Bound on one non-stream JSON response body (`/models`, account endpoints).
pub(crate) const JSON_BODY_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Bound on reading a non-success response body. The bytes are inspected only
/// to classify a failure (e.g. a zero-retention rejection) and are never
/// surfaced or logged.
pub(crate) const ERROR_BODY_MAX_BYTES: usize = 8 * 1024;
/// Bound on one SSE frame before its terminator arrives.
const SSE_FRAME_MAX_BYTES: usize = 1024 * 1024;
/// Bound on all raw bytes read from one SSE stream.
const SSE_STREAM_MAX_BYTES: usize = 16 * 1024 * 1024;
/// Bound on accumulated reply + reasoning text per stream.
const STREAM_TEXT_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Bound on distinct streamed tool calls per round.
const MAX_TOOL_CALLS_PER_ROUND: usize = 64;
const TOOL_CALL_ID_MAX_BYTES: usize = 256;
const TOOL_CALL_NAME_MAX_BYTES: usize = 128;
/// Per-call and per-round argument bounds.
const TOOL_CALL_ARGUMENTS_MAX_BYTES: usize = 1024 * 1024;
const TOOL_CALL_TOTAL_ARGUMENTS_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Bound on model entries returned by one provider listing.
const MAX_MODEL_ENTRIES: usize = 2000;
const MODEL_NAME_MAX_CHARS: usize = 200;

/// One client for every provider request. A `reqwest::Client` owns a
/// connection pool and the TLS config; building one per request throws
/// both away. Built once; the outcome is kept as a `Result` because the
/// TLS backend can fail to initialise, and the request paths return it.
static CLIENT: LazyLock<std::result::Result<reqwest::Client, String>> = LazyLock::new(|| {
	reqwest::Client::builder().connect_timeout(CONNECT_TIMEOUT).build().map_err(|e| e.to_string())
});

/// Maps a `reqwest` failure to a typed provider error without its diagnostic
/// text: reqwest errors carry URLs and transport details that must not reach
/// responses, logs or the model.
pub(crate) fn request_error(error: reqwest::Error) -> Error {
	if error.is_timeout() {
		Error::Provider(ProviderError::Timeout)
	} else {
		Error::Provider(ProviderError::Transport)
	}
}

/// Reads a response body with an explicit byte cap. A declared larger
/// `Content-Length` fails before reading; a streamed body that grows past the
/// cap fails as soon as the cap is crossed. The cap-plus-one check is exact:
/// `body.len() + chunk.len() > limit` rejects the first overflowing byte.
pub(crate) async fn read_body_bounded(
	response: reqwest::Response,
	limit: usize,
) -> Result<Vec<u8>> {
	if let Some(length) = response.content_length()
		&& length > limit as u64
	{
		return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
	}
	let mut stream = response.bytes_stream();
	let mut body = Vec::new();
	while let Some(chunk) = stream.next().await {
		let chunk = chunk.map_err(request_error)?;
		if body.len().saturating_add(chunk.len()) > limit {
			return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
		}
		body.extend_from_slice(&chunk);
	}
	Ok(body)
}

/// Reads at most [`ERROR_BODY_MAX_BYTES`] of a non-success response for
/// classification only. Read errors and overflow stop the read and still let
/// the caller classify by status.
pub(crate) async fn read_error_body(response: reqwest::Response) -> Vec<u8> {
	let mut stream = response.bytes_stream();
	let mut body = Vec::new();
	while body.len() < ERROR_BODY_MAX_BYTES {
		let Some(Ok(chunk)) = stream.next().await else {
			break;
		};
		let remaining = ERROR_BODY_MAX_BYTES - body.len();
		let keep = remaining.min(chunk.len());
		body.extend_from_slice(&chunk[..keep]);
	}
	body
}

/// Classifies a non-success HTTP response into a typed provider error. The
/// body is inspected only for the documented zero-retention rejection wording
/// when the request asked for zero retention; the text is never returned,
/// logged or persisted.
pub(crate) fn classify_http_status(
	status: reqwest::StatusCode,
	zero_retention_requested: bool,
	body: &[u8],
) -> ProviderError {
	match status.as_u16() {
		401 | 403 => return ProviderError::Authentication,
		429 => return ProviderError::RateLimit,
		408 | 504 => return ProviderError::Timeout,
		_ => {},
	}
	if zero_retention_requested && is_zero_retention_rejection(body) {
		return ProviderError::ZeroRetentionUnsupported;
	}
	if status.is_client_error() {
		ProviderError::InvalidRequest
	} else {
		ProviderError::InvalidResponse
	}
}

/// Providers signal a zero-retention rejection with error wording instead of a
/// structured code; this is the single classification point, and it only runs
/// for requests that asked for zero retention. It matches on a bounded body
/// prefix that is then discarded, so no raw provider text escapes.
fn is_zero_retention_rejection(body: &[u8]) -> bool {
	String::from_utf8_lossy(body).to_lowercase().contains("data policy")
}

/// Char-boundary-safe truncation to at most `max_chars` characters.
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
	if text.chars().count() <= max_chars {
		return text.to_owned();
	}
	let cut = text.char_indices().nth(max_chars).map(|(index, _)| index).unwrap_or(text.len());
	text[..cut].to_owned()
}

/// Adapter for any OpenAI chat-completions-compatible endpoint
/// (OpenRouter, Groq, DeepSeek, Mistral, Ollama, vLLM, ...): one standard
/// wire format, only `base_url` and the key change. Built on raw reqwest +
/// hand-rolled SSE parsing, no SDK — proven by `prototypes/openai-compat-demo/`.
pub struct OpenAiAdapter {
	/// The shared client, or why it could not be built (see [`CLIENT`]).
	client: std::result::Result<reqwest::Client, String>,
	/// No trailing slash, e.g. `https://openrouter.ai/api/v1`.
	base_url: String,
	api_key: ProviderApiKey,
	/// Provider-specific request extras, merged into the top-level JSON body
	/// (e.g. OpenRouter's ZDR routing preference).
	extra_body: Option<Box<ExtraBodyFn>>,
	/// Per-request headers for the chat call (e.g. Command Code's ZDR
	/// header). Not applied to `/models`.
	extra_headers: Option<Box<ExtraHeadersFn>>,
	/// Turns a raw `/models` entry into a [`p::ModelInfo`]; provider-specific
	/// because only `id` is standardized.
	parse_model: Option<Box<ModelParserFn>>,
}

type ExtraBodyFn = dyn Fn(&p::ChatRequest) -> Option<Value> + Send + Sync;
type ExtraHeadersFn = dyn Fn(&p::ChatRequest) -> Vec<(String, String)> + Send + Sync;
type ModelParserFn = dyn Fn(&Value) -> Option<p::ModelInfo> + Send + Sync;

impl OpenAiAdapter {
	pub fn new(base_url: impl Into<String>, api_key: &ProviderApiKey) -> Self {
		Self {
			client: CLIENT.clone(),
			base_url: base_url.into(),
			api_key: api_key.clone(),
			extra_body: None,
			extra_headers: None,
			parse_model: None,
		}
	}

	pub fn with_extra_headers(
		mut self,
		f: impl Fn(&p::ChatRequest) -> Vec<(String, String)> + Send + Sync + 'static,
	) -> Self {
		self.extra_headers = Some(Box::new(f));
		self
	}

	pub fn with_extra_body(
		mut self,
		f: impl Fn(&p::ChatRequest) -> Option<Value> + Send + Sync + 'static,
	) -> Self {
		self.extra_body = Some(Box::new(f));
		self
	}

	pub fn with_model_parser(
		mut self,
		f: impl Fn(&Value) -> Option<p::ModelInfo> + Send + Sync + 'static,
	) -> Self {
		self.parse_model = Some(Box::new(f));
		self
	}

	/// The shared HTTP client. Errors only when it could not be built, in
	/// which case no request can be sent at all.
	fn client(&self) -> Result<&reqwest::Client> {
		self.client.as_ref().map_err(|_| Error::Provider(ProviderError::Transport))
	}

	/// Lists the provider's models via `GET {base_url}/models` — part of the
	/// OpenAI-compatible standard, but only `data[].id` is guaranteed; richer
	/// metadata comes from the [`Self::with_model_parser`] hook.
	pub async fn list_models(&self) -> Result<Vec<p::ModelInfo>> {
		let parsed = self.get_json("/models").await?;
		let entries =
			parsed["data"].as_array().ok_or(Error::Provider(ProviderError::InvalidResponse))?;
		if entries.len() > MAX_MODEL_ENTRIES {
			return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
		}

		Ok(entries
			.iter()
			.filter_map(|m| match self.parse_model.as_ref() {
				Some(parse) => parse(m),
				None => parse_standard_model(m),
			})
			.filter(|model| {
				let id = model.id.trim();
				!id.is_empty() && id.chars().count() <= MODEL_ID_MAX_CHARS
			})
			.map(|mut model| {
				model.name = truncate_chars(&model.name, MODEL_NAME_MAX_CHARS);
				model
			})
			.collect())
	}

	/// GETs one JSON path with bearer auth when a key is set; used for
	/// `/models` and provider-specific endpoints such as OpenRouter's `/key`.
	pub async fn get_json(&self, path: &str) -> Result<Value> {
		let mut builder = self.client()?.get(format!("{}{path}", self.base_url));
		if !self.api_key.expose().is_empty() {
			builder = builder.bearer_auth(self.api_key.expose());
		}
		let request = async {
			let response = builder.send().await.map_err(request_error)?;
			let status = response.status();
			if !status.is_success() {
				let body = read_error_body(response).await;
				tracing::warn!("provider {path} error response: {status}, {} bytes", body.len());
				return Err(Error::Provider(classify_http_status(status, false, &body)));
			}
			let body = read_body_bounded(response, JSON_BODY_MAX_BYTES).await?;
			let text = String::from_utf8(body)
				.map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;
			serde_json::from_str(&text).map_err(|e| {
				tracing::debug!("provider {path} response parse at {}", json_error_location(&e));
				Error::Provider(ProviderError::InvalidResponse)
			})
		};
		time::timeout(JSON_REQUEST_TIMEOUT, request)
			.await
			.map_err(|_| Error::Provider(ProviderError::Timeout))?
	}

	/// POSTs one JSON body to the provider root with bearer auth; used by
	/// providers whose account endpoint is task-shaped (Runware).
	pub async fn post_json(&self, body: &Value) -> Result<Value> {
		let mut builder = self.client()?.post(&self.base_url).json(body);
		if !self.api_key.expose().is_empty() {
			builder = builder.bearer_auth(self.api_key.expose());
		}
		let request = async {
			let response = builder.send().await.map_err(request_error)?;
			let status = response.status();
			if !status.is_success() {
				let body = read_error_body(response).await;
				tracing::warn!("provider account error response: {status}, {} bytes", body.len());
				return Err(Error::Provider(classify_http_status(status, false, &body)));
			}
			let body = read_body_bounded(response, JSON_BODY_MAX_BYTES).await?;
			let text = String::from_utf8(body)
				.map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;
			serde_json::from_str(&text).map_err(|e| {
				tracing::debug!("provider account response parse at {}", json_error_location(&e));
				Error::Provider(ProviderError::InvalidResponse)
			})
		};
		time::timeout(JSON_REQUEST_TIMEOUT, request)
			.await
			.map_err(|_| Error::Provider(ProviderError::Timeout))?
	}

	fn build_body(&self, request: &p::ChatRequest) -> Result<Value> {
		let messages = wire_messages(&request.messages);
		let mut body = json!({
			"model": request.model,
			"messages": messages?,
			"stream": true,
			"stream_options": { "include_usage": true },
		});
		if !request.tools.is_empty() {
			body["tools"] = json!(
				request
					.tools
					.iter()
					.map(|t| json!({
						"type": "function",
						"function": {
							"name": t.name,
							"description": t.description,
							"parameters": t.parameters,
						},
					}))
					.collect::<Vec<_>>()
			);
		}
		if let Some(effort) = request.effort {
			body["reasoning_effort"] = json!(effort.as_str());
		}
		if let Some(extra) = self.extra_body.as_ref().and_then(|f| f(request))
			&& let (Some(body_obj), Some(extra_obj)) = (body.as_object_mut(), extra.as_object())
		{
			body_obj.extend(extra_obj.clone());
		}
		Ok(body)
	}
}

/// The only field the standard guarantees on a `/models` entry.
fn parse_standard_model(m: &Value) -> Option<p::ModelInfo> {
	let id = m["id"].as_str()?.to_string();
	Some(p::ModelInfo {
		name: id.clone(),
		id,
		context_length: None,
		pricing: None,
	})
}

fn message_body(m: &p::ChatMessage) -> Result<Value> {
	Ok(match m.role {
		p::ChatRole::System => json!({ "role": "system", "content": m.content.text()? }),
		p::ChatRole::User => match &m.content {
			p::ChatContent::Text(text) => json!({ "role": "user", "content": text }),
			p::ChatContent::Multimodal(parts) => json!({
				"role": "user",
				// OpenAI multimodal shape; every compatible provider accepts it
				"content": parts.iter().map(content_part_body).collect::<Vec<_>>(),
			}),
		},
		p::ChatRole::Assistant => {
			let mut v = json!({ "role": "assistant", "content": m.content.text()? });
			if !m.tool_calls.is_empty() {
				v["tool_calls"] = json!(
					m.tool_calls
						.iter()
						.map(|c| json!({
							"id": c.id,
							"type": "function",
							"function": { "name": c.name, "arguments": c.arguments_json },
						}))
						.collect::<Vec<_>>()
				);
			}
			v
		},
		p::ChatRole::Tool => json!({
			"role": "tool",
			"tool_call_id": m.tool_call_id.as_deref().ok_or(Error::Provider(
				ProviderError::InvalidRequest
			))?,
			// Image parts never ride on a tool result — `wire_messages`
			// moves them onto a following user message before this runs.
			"content": m.content.text()?,
		}),
	})
}

/// The message list on the wire. Tool results that carry images keep their
/// text note on the `tool` message; the images go out as one `user`
/// message after each run of consecutive image-bearing tool results.
/// Image parts on `tool` messages are not portable: Mistral rejects them
/// outright and LM Studio drops them silently, while every backend accepts
/// images on a `user` message.
fn wire_messages(messages: &[p::ChatMessage]) -> Result<Vec<Value>> {
	let mut out: Vec<Value> = Vec::with_capacity(messages.len());
	// Images from consecutive tool results, as (tool_call_id, wire parts).
	let mut pending: Vec<(String, Vec<Value>)> = Vec::new();

	for m in messages {
		let images: Vec<Value> = match (&m.role, &m.content) {
			(p::ChatRole::Tool, p::ChatContent::Multimodal(parts)) => parts
				.iter()
				.filter(|part| matches!(part, p::ChatPart::Image { .. }))
				.map(content_part_body)
				.collect(),
			_ => Vec::new(),
		};
		if images.is_empty() {
			flush_images(&mut out, &mut pending);
			out.push(message_body(m)?);
			continue;
		}
		let text = match &m.content {
			p::ChatContent::Text(text) => text.clone(),
			p::ChatContent::Multimodal(parts) => parts
				.iter()
				.filter_map(|part| match part {
					p::ChatPart::Text(text) => Some(text.as_str()),
					_ => None,
				})
				.collect::<Vec<_>>()
				.join("\n"),
		};
		let call_id = m
			.tool_call_id
			.clone()
			.ok_or(Error::Provider(ProviderError::InvalidRequest))?;
		let note = p::ChatMessage {
			role: p::ChatRole::Tool,
			content: p::ChatContent::Text(text),
			tool_call_id: m.tool_call_id.clone(),
			tool_calls: Vec::new(),
		};
		out.push(message_body(&note)?);
		pending.push((call_id, images));
	}
	flush_images(&mut out, &mut pending);
	Ok(out)
}

/// Emits the images collected from consecutive image-bearing tool results
/// as one user message: a text part naming each source tool call, then its
/// images, so the model knows where each image came from.
fn flush_images(out: &mut Vec<Value>, pending: &mut Vec<(String, Vec<Value>)>) {
	if pending.is_empty() {
		return;
	}
	let mut parts: Vec<Value> = Vec::new();
	for (call_id, images) in pending.drain(..) {
		parts.push(json!({
			"type": "text",
			"text": format!("Image result of tool call {call_id}"),
		}));
		parts.extend(images);
	}
	out.push(json!({ "role": "user", "content": parts }));
}

/// One multimodal content part on the wire.
fn content_part_body(part: &p::ChatPart) -> Value {
	match part {
		p::ChatPart::Text(text) => json!({ "type": "text", "text": text }),
		p::ChatPart::Image {
			media_type,
			data,
		} => json!({
			"type": "image_url",
			"image_url": { "url": format!("data:{};base64,{data}", media_type.as_str()) },
		}),
	}
}

impl p::Provider for OpenAiAdapter {
	async fn stream_chat(&self, request: p::ChatRequest) -> Result<p::ProviderStream> {
		let body = self.build_body(&request)?;
		let mut builder =
			self.client()?.post(format!("{}/chat/completions", self.base_url)).json(&body);
		if !self.api_key.expose().is_empty() {
			builder = builder.bearer_auth(self.api_key.expose());
		}
		if let Some(headers) = self.extra_headers.as_ref().map(|f| f(&request)) {
			for (name, value) in headers {
				builder = builder.header(name, value);
			}
		}

		let limits = StreamLimits::default();
		let response = time::timeout(limits.response_header_timeout, builder.send())
			.await
			.map_err(|_| Error::Provider(ProviderError::Timeout))?
			.map_err(request_error)?;
		if !response.status().is_success() {
			let status = response.status();
			// Reading an error body is bounded in both bytes and time; a
			// stalled error response still classifies by status.
			let body =
				time::timeout(limits.idle, read_error_body(response)).await.unwrap_or_default();
			// The body is untrusted provider text and can echo request content:
			// log its size only, and classify into safe metadata.
			tracing::error!(
				"provider chat completions error response: {status}, {} bytes",
				body.len()
			);
			return Err(Error::Provider(classify_http_status(
				status,
				request.zero_retention.value(),
				&body,
			)));
		}

		let (tx, rx) = tokio::sync::mpsc::channel::<p::ProviderEvent>(32);
		tokio::spawn(stream_sse(response, request.zero_retention.value(), tx));
		Ok(ReceiverStream::new(rx).boxed())
	}
}

/// Limits for one SSE stream, injectable so tests can exercise bounds without
/// waiting for production timeouts.
#[derive(Debug, Clone, Copy)]
struct StreamLimits {
	response_header_timeout: Duration,
	idle: Duration,
	total: Duration,
	max_frame_bytes: usize,
	max_stream_bytes: usize,
	max_text_bytes: usize,
	max_tool_calls: usize,
	max_tool_call_id_bytes: usize,
	max_tool_call_name_bytes: usize,
	max_tool_call_arguments_bytes: usize,
	max_tool_call_total_arguments_bytes: usize,
}

impl Default for StreamLimits {
	fn default() -> Self {
		Self {
			response_header_timeout: RESPONSE_HEADER_TIMEOUT,
			idle: STREAM_IDLE_TIMEOUT,
			total: STREAM_TOTAL_TIMEOUT,
			max_frame_bytes: SSE_FRAME_MAX_BYTES,
			max_stream_bytes: SSE_STREAM_MAX_BYTES,
			max_text_bytes: STREAM_TEXT_MAX_BYTES,
			max_tool_calls: MAX_TOOL_CALLS_PER_ROUND,
			max_tool_call_id_bytes: TOOL_CALL_ID_MAX_BYTES,
			max_tool_call_name_bytes: TOOL_CALL_NAME_MAX_BYTES,
			max_tool_call_arguments_bytes: TOOL_CALL_ARGUMENTS_MAX_BYTES,
			max_tool_call_total_arguments_bytes: TOOL_CALL_TOTAL_ARGUMENTS_MAX_BYTES,
		}
	}
}

/// Reads the SSE body, maps each frame to our events and sends them.
/// Text deltas pass through; tool-call fragments are accumulated (and emitted
/// as bounded `ToolDelta` metadata for the UI) so the terminal `Done` carries
/// them assembled.
async fn stream_sse(
	response: reqwest::Response,
	zero_retention_requested: bool,
	tx: tokio::sync::mpsc::Sender<p::ProviderEvent>,
) {
	stream_sse_with_limits(response, zero_retention_requested, StreamLimits::default(), tx).await;
}

async fn stream_sse_with_limits(
	response: reqwest::Response,
	zero_retention_requested: bool,
	limits: StreamLimits,
	tx: tokio::sync::mpsc::Sender<p::ProviderEvent>,
) {
	let started = Instant::now();
	let mut stream = response.bytes_stream();
	let mut frames = SseFrames::with_limit(limits.max_frame_bytes);
	let mut state = ParseState::new(limits, zero_retention_requested);
	let mut total_bytes = 0usize;

	loop {
		let Some(remaining) = limits.total.checked_sub(started.elapsed()) else {
			fail_stream(&tx, ProviderError::Timeout).await;
			return;
		};
		let next = match time::timeout(limits.idle.min(remaining), stream.next()).await {
			Ok(next) => next,
			Err(_) => {
				fail_stream(&tx, ProviderError::Timeout).await;
				return;
			},
		};
		let Some(chunk) = next else {
			break;
		};
		let bytes = match chunk {
			Ok(bytes) => bytes,
			Err(e) => {
				let error = if e.is_timeout() {
					ProviderError::Timeout
				} else {
					ProviderError::Transport
				};
				fail_stream(&tx, error).await;
				return;
			},
		};
		total_bytes = total_bytes.saturating_add(bytes.len());
		if total_bytes > limits.max_stream_bytes {
			fail_stream(&tx, ProviderError::ResponseLimitExceeded).await;
			return;
		}
		let complete = match frames.push(&bytes) {
			Ok(frames) => frames,
			Err(Error::Provider(error)) => {
				fail_stream(&tx, error).await;
				return;
			},
			Err(_) => {
				fail_stream(&tx, ProviderError::InvalidResponse).await;
				return;
			},
		};
		match send_frames(complete, &mut state, &tx).await {
			Ok(true) => return,
			Ok(false) => {},
			Err(Error::Provider(error)) => {
				fail_stream(&tx, error).await;
				return;
			},
			Err(_) => {
				fail_stream(&tx, ProviderError::InvalidResponse).await;
				return;
			},
		}
	}

	// Some providers close the stream without a final blank line or event.
	let complete = match frames.finish() {
		Ok(frames) => frames,
		Err(Error::Provider(error)) => {
			fail_stream(&tx, error).await;
			return;
		},
		Err(_) => {
			fail_stream(&tx, ProviderError::InvalidResponse).await;
			return;
		},
	};
	match send_frames(complete, &mut state, &tx).await {
		Ok(true) => return,
		Err(Error::Provider(error)) => {
			fail_stream(&tx, error).await;
			return;
		},
		Err(_) => {
			fail_stream(&tx, ProviderError::InvalidResponse).await;
			return;
		},
		Ok(false) => {},
	}
	if !state.done {
		let _ = tx
			.send(p::ProviderEvent::Done {
				tool_calls: state.assemble(),
				finish_reason: state.finish_reason.take(),
				usage: None,
			})
			.await;
	}
}

async fn fail_stream(tx: &tokio::sync::mpsc::Sender<p::ProviderEvent>, error: ProviderError) {
	let _ = tx.send(p::ProviderEvent::Error(error)).await;
}

/// Sends the events of complete frames. Returns true when the stream is over.
async fn send_frames(
	frames: Vec<String>,
	state: &mut ParseState,
	tx: &tokio::sync::mpsc::Sender<p::ProviderEvent>,
) -> Result<bool> {
	for frame in &frames {
		if send_frame(frame, state, tx).await? {
			return Ok(true);
		}
	}
	Ok(false)
}

/// Parses one frame's `data:` lines into events and sends them. Returns true
/// when the stream is over: a terminal event went out, or the consumer is
/// gone and there is nothing left to stream to.
async fn send_frame(
	frame: &str,
	state: &mut ParseState,
	tx: &tokio::sync::mpsc::Sender<p::ProviderEvent>,
) -> Result<bool> {
	for line in frame.lines() {
		// `: OPENROUTER PROCESSING` style comments, `event:` and empty
		// lines carry no payload. The space after `data:` is optional.
		let Some(data) = line.strip_prefix("data:") else {
			continue;
		};
		let data = data.strip_prefix(' ').unwrap_or(data);
		if data.trim() == "[DONE]" {
			if !state.done {
				state.done = true;
				let _ = tx
					.send(p::ProviderEvent::Done {
						tool_calls: state.assemble(),
						finish_reason: state.finish_reason.take(),
						usage: None,
					})
					.await;
			}
			return Ok(true);
		}
		let Ok(v) = serde_json::from_str::<Value>(data) else {
			continue; // keep-alive frames or formats we don't care about
		};

		for event in map_frame(&v, state)? {
			let terminal =
				matches!(event, p::ProviderEvent::Done { .. } | p::ProviderEvent::Error(_));
			if tx.send(event).await.is_err() {
				return Ok(true);
			}
			if terminal {
				return Ok(true);
			}
		}
	}
	Ok(false)
}

/// Buffers raw SSE bytes and hands out complete frames. Bytes are held until
/// their terminator arrives, so a multi-byte character cut across two chunks
/// is never decoded on its own. A frame (terminated or still buffering) that
/// grows past the limit fails the stream.
struct SseFrames {
	buf: Vec<u8>,
	max_frame_bytes: usize,
}

impl Default for SseFrames {
	fn default() -> Self {
		Self::with_limit(SSE_FRAME_MAX_BYTES)
	}
}

impl SseFrames {
	fn with_limit(max_frame_bytes: usize) -> Self {
		Self {
			buf: Vec::new(),
			max_frame_bytes,
		}
	}

	/// Adds a chunk and returns every frame it completes.
	fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>> {
		self.buf.extend_from_slice(chunk);
		let mut frames = Vec::new();
		while let Some((end, sep_len)) = frame_end(&self.buf) {
			if end > self.max_frame_bytes {
				self.buf.clear();
				return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
			}
			frames.push(String::from_utf8_lossy(&self.buf[..end]).into_owned());
			self.buf.drain(..end + sep_len);
		}
		if self.buf.len() > self.max_frame_bytes {
			self.buf.clear();
			return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
		}
		Ok(frames)
	}

	/// The frame still in the buffer when the body ends, if any.
	fn finish(&mut self) -> Result<Vec<String>> {
		if self.buf.is_empty() {
			return Ok(Vec::new());
		}
		if self.buf.len() > self.max_frame_bytes {
			self.buf.clear();
			return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
		}
		let frame = String::from_utf8_lossy(&self.buf).into_owned();
		self.buf.clear();
		Ok(vec![frame])
	}
}

/// Start and length of the blank line ending the next frame, if the buffer
/// holds one. Line endings may be LF, CRLF or a mix of both. UTF-8
/// continuation bytes are always `>= 0x80`, so these ASCII sequences can
/// never match inside a character.
fn frame_end(buf: &[u8]) -> Option<(usize, usize)> {
	let separators: [(&[u8], usize); 3] =
		[(&b"\n\n"[..], 2), (&b"\r\n\r\n"[..], 4), (&b"\n\r\n"[..], 3)];

	separators
		.iter()
		.filter_map(|(sep, len)| buf.windows(*len).position(|w| w == *sep).map(|pos| (pos, *len)))
		.min_by_key(|(pos, _)| *pos)
}

#[derive(Debug)]
struct ParseState {
	/// Tool-call fragments by delta index, kept in call order: `None` slots
	/// are indexes we haven't seen a fragment for (parallel calls).
	calls: Vec<Option<PartialCall>>,
	finish_reason: Option<p::FinishReason>,
	/// A terminal event was already emitted for this stream.
	done: bool,
	/// The request asked for zero-retention routing; only then can a provider
	/// error be classified as a zero-retention rejection.
	zero_retention_requested: bool,
	/// Accumulated reply + reasoning text bytes.
	output_bytes: usize,
	/// Accumulated tool-call argument bytes across every call.
	tool_arguments_total: usize,
	limits: StreamLimits,
}

#[derive(Debug, Default)]
struct PartialCall {
	id: String,
	name: String,
	arguments: String,
}

impl PartialCall {
	/// The full call as assembled, for the terminal `Done`.
	fn snapshot(&self, index: usize) -> p::ToolCall {
		p::ToolCall {
			id: if self.id.is_empty() {
				format!("call_{index}")
			} else {
				self.id.clone()
			},
			name: self.name.clone(),
			arguments_json: self.arguments.clone(),
		}
	}

	/// Bounded metadata for the UI's running-tool state; arguments are only
	/// sent assembled in the terminal `Done`.
	fn delta(&self, index: usize) -> p::ToolCallDelta {
		p::ToolCallDelta {
			index,
			id: (!self.id.is_empty()).then(|| self.id.clone()),
			name: self.name.clone(),
		}
	}
}

impl ParseState {
	fn new(limits: StreamLimits, zero_retention_requested: bool) -> Self {
		Self {
			calls: Vec::new(),
			finish_reason: None,
			done: false,
			zero_retention_requested,
			output_bytes: 0,
			tool_arguments_total: 0,
			limits,
		}
	}

	fn fragment(&mut self, index: usize) -> &mut PartialCall {
		if index >= self.calls.len() {
			self.calls.resize_with(index + 1, || None);
		}
		self.calls[index].get_or_insert_with(PartialCall::default)
	}

	/// Merges one streamed tool-call fragment into its slot (the first chunk
	/// carries id + name, later chunks append argument fragments) and returns
	/// bounded metadata for the UI. Indexes are validated with a checked
	/// conversion and the count/ID/name/argument bounds before any allocation.
	fn absorb(&mut self, tc: &Value) -> Result<p::ToolCallDelta> {
		let raw_index = tc["index"].as_u64().unwrap_or_default();
		let index = usize::try_from(raw_index)
			.map_err(|_| Error::Provider(ProviderError::ResponseLimitExceeded))?;
		if index >= self.limits.max_tool_calls {
			return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
		}
		if let Some(id) = tc["id"].as_str()
			&& id.len() > self.limits.max_tool_call_id_bytes
		{
			return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
		}
		let name_fragment = tc["function"]["name"].as_str();
		let arguments_fragment = tc["function"]["arguments"].as_str();
		let arguments_len = arguments_fragment.map_or(0, str::len);
		if arguments_len > 0
			&& self.tool_arguments_total.saturating_add(arguments_len)
				> self.limits.max_tool_call_total_arguments_bytes
		{
			return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
		}

		let max_name = self.limits.max_tool_call_name_bytes;
		let max_arguments = self.limits.max_tool_call_arguments_bytes;
		let delta = {
			let entry = self.fragment(index);
			if let Some(id) = tc["id"].as_str() {
				entry.id = id.to_string();
			}
			if let Some(name) = name_fragment {
				if entry.name.len().saturating_add(name.len()) > max_name {
					return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
				}
				entry.name.push_str(name);
			}
			if let Some(args) = arguments_fragment {
				if entry.arguments.len().saturating_add(args.len()) > max_arguments {
					return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
				}
				entry.arguments.push_str(args);
			}
			entry.delta(index)
		};
		self.tool_arguments_total = self.tool_arguments_total.saturating_add(arguments_len);
		Ok(delta)
	}

	/// The assembled calls for the terminal `Done`, cloned once per call.
	fn assemble(&self) -> Vec<p::ToolCall> {
		self.calls
			.iter()
			.enumerate()
			.filter_map(|(index, call)| {
				let c = call.as_ref()?;
				let mut call = c.snapshot(index);
				// Providers normally stream at least "{}"; empty would
				// break the tool executor's JSON parse.
				if call.arguments_json.is_empty() {
					call.arguments_json = "{}".to_string();
				}
				Some(call)
			})
			.collect()
	}

	fn add_output_bytes(&mut self, bytes: usize) -> Result<()> {
		let total = self.output_bytes.saturating_add(bytes);
		if total > self.limits.max_text_bytes {
			return Err(Error::Provider(ProviderError::ResponseLimitExceeded));
		}
		self.output_bytes = total;
		Ok(())
	}
}

/// Classifies a mid-stream provider error object into a typed error. Only
/// structured numeric codes and a zero-retention request's documented wording
/// are inspected; the message itself is never surfaced.
fn classify_error_value(error: &Value, zero_retention_requested: bool) -> ProviderError {
	if zero_retention_requested
		&& error
			.get("message")
			.and_then(Value::as_str)
			.is_some_and(|message| message.to_lowercase().contains("data policy"))
	{
		return ProviderError::ZeroRetentionUnsupported;
	}
	match error.get("code").and_then(Value::as_u64) {
		Some(401 | 403) => ProviderError::Authentication,
		Some(429) => ProviderError::RateLimit,
		Some(408 | 504) => ProviderError::Timeout,
		Some(code) if (400..500).contains(&code) => ProviderError::InvalidRequest,
		_ => ProviderError::InvalidResponse,
	}
}

fn map_frame(v: &Value, state: &mut ParseState) -> Result<Vec<p::ProviderEvent>> {
	// Provider-side errors arrive as a frame with an `error` object instead of
	// choices (OpenRouter does this mid-stream).
	if let Some(err) = v.get("error") {
		state.done = true;
		let error = classify_error_value(err, state.zero_retention_requested);
		return Ok(vec![p::ProviderEvent::Error(error)]);
	}

	let choice = &v["choices"][0];
	let delta = &choice["delta"];
	let mut events = Vec::new();

	if let Some(t) = delta["content"].as_str() {
		state.add_output_bytes(t.len())?;
		events.push(p::ProviderEvent::Delta(t.to_string()));
	}
	// OpenRouter names it `reasoning`, OpenAI o-series `reasoning_content`.
	if let Some(t) = delta["reasoning"].as_str().or_else(|| delta["reasoning_content"].as_str()) {
		state.add_output_bytes(t.len())?;
		events.push(p::ProviderEvent::ReasoningDelta(t.to_string()));
	}

	// Tool-call fragments: the first chunk carries id + name, later chunks
	// append argument fragments; merge by index. The UI gets bounded metadata
	// (no growing argument copies); the tool loop consumes the assembled
	// calls in `Done`.
	if let Some(parts) = delta["tool_calls"].as_array() {
		for tc in parts {
			events.push(p::ProviderEvent::ToolDelta(state.absorb(tc)?));
		}
	}

	if let Some(reason) = choice["finish_reason"].as_str() {
		state.finish_reason = Some(p::FinishReason::parse(reason));
	}
	// The usage-bearing chunk is the accounting frame; it repeats
	// `finish_reason` on a content-free delta and always arrives after the
	// content. The first one closes the round with its usage attached.
	if let Some(usage) = v.get("usage").and_then(parse_usage) {
		state.done = true;
		events.push(p::ProviderEvent::Done {
			tool_calls: state.assemble(),
			finish_reason: state.finish_reason.take(),
			usage: Some(usage),
		});
	}
	Ok(events)
}

/// Parses the OpenAI-style `usage` object: token counts everywhere, cache
/// read count nested under `prompt_tokens_details` (or a flat `cached_tokens`),
/// and OpenRouter's exact `cost`.
fn parse_usage(usage: &Value) -> Option<p::Usage> {
	let prompt_tokens = PromptTokens::new(usage["prompt_tokens"].as_u64()?);
	let completion_tokens = CompletionTokens::new(usage["completion_tokens"].as_u64()?);
	let cached_tokens = usage["prompt_tokens_details"]["cached_tokens"]
		.as_u64()
		.or_else(|| usage["cached_tokens"].as_u64())
		.map(CachedTokens::new);
	let cost = usage["cost"].as_f64().and_then(|value| CostUsd::try_new(value).ok());
	Some(p::Usage {
		prompt_tokens,
		completion_tokens,
		cached_tokens,
		cost,
	})
}

#[cfg(test)]
#[path = "adapters.test.rs"]
mod tests;
