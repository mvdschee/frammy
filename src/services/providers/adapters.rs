//! OpenAI-compatible chat completion adapter for provider APIs.

use crate::{
	Error, Result,
	core::models::{
		providers::ProviderApiKey,
		usage::{CachedTokens, CompletionTokens, CostUsd, PromptTokens},
	},
	services::providers as p,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};
use tokio_stream::wrappers::ReceiverStream;

/// Upper bound on connecting to a provider. Streams get no read timeout on
/// purpose: a slow model is not a failure.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// One client for every provider request. A `reqwest::Client` owns a
/// connection pool and the TLS config; building one per request throws
/// both away. Built once; the outcome is kept as a `Result` because the
/// TLS backend can fail to initialise, and the request paths return it.
static CLIENT: LazyLock<std::result::Result<reqwest::Client, String>> = LazyLock::new(|| {
	reqwest::Client::builder().connect_timeout(CONNECT_TIMEOUT).build().map_err(|e| e.to_string())
});

/// Adapter for any OpenAI chat-completions-compatible endpoint
/// (OpenRouter, Groq, DeepSeek, Mistral, Ollama, vLLM, ...): one standard
/// wire format, only `base_url` and the key change. Built on raw reqwest +
/// hand-rolled SSE parsing, no SDK — proven by `prototypes/openai_compat_demo.rs`.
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
		self.client.as_ref().map_err(|e| Error::Provider(format!("http client: {e}")))
	}

	/// Lists the provider's models via `GET {base_url}/models` — part of the
	/// OpenAI-compatible standard, but only `data[].id` is guaranteed; richer
	/// metadata comes from the [`Self::with_model_parser`] hook.
	pub async fn list_models(&self) -> Result<Vec<p::ModelInfo>> {
		let parsed = self.get_json("/models").await?;
		let entries = parsed["data"]
			.as_array()
			.ok_or_else(|| Error::Provider("models response without a data list".to_string()))?;

		Ok(entries
			.iter()
			.filter_map(|m| match self.parse_model.as_ref() {
				Some(parse) => parse(m),
				None => parse_standard_model(m),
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
		let response = builder.send().await.map_err(|e| {
			Error::Provider(format!("{path} request: cannot reach {}: {e}", self.base_url))
		})?;
		let body = read_provider_body(path, &self.base_url, response).await?;
		serde_json::from_str(&body).map_err(|e| Error::Provider(format!("{path} parse: {e}")))
	}

	/// POSTs one JSON body to the provider root with bearer auth; used by
	/// providers whose account endpoint is task-shaped (Runware).
	pub async fn post_json(&self, body: &Value) -> Result<Value> {
		let mut builder = self.client()?.post(&self.base_url).json(body);
		if !self.api_key.expose().is_empty() {
			builder = builder.bearer_auth(self.api_key.expose());
		}
		let response = builder.send().await.map_err(|e| {
			Error::Provider(format!("post request: cannot reach {}: {e}", self.base_url))
		})?;
		let text = read_provider_body("post", &self.base_url, response).await?;
		serde_json::from_str(&text).map_err(|e| Error::Provider(format!("post parse: {e}")))
	}

	fn build_body(&self, request: &p::ChatRequest) -> Result<Value> {
		let messages: Result<Vec<Value>> = request.messages.iter().map(message_body).collect();
		let mut body = json!({
			"model": request.model,
			"messages": messages?,
			"stream": true,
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

/// Cap on a raw error body kept for the server log. The full error envelope
/// (code, param, upstream detail, request id) is what an admin needs to
/// diagnose a rejection; only `extract_error_message` reaches the client.
const LOG_BODY_LIMIT: usize = 2000;

/// Pulls the human-readable message out of an error body. Providers disagree
/// on the envelope — OpenAI-style `{"error":{"message":..}}`, Z.ai-style
/// `{"message":..}`, or a plain-text body — so fall back to a truncated raw
/// body. The result goes on the wire to the user, keep it free of JSON noise.
fn extract_error_message(body: &str) -> String {
	if let Ok(v) = serde_json::from_str::<Value>(body)
		&& let Some(msg) = v["error"]["message"].as_str().or_else(|| v["message"].as_str())
	{
		return msg.to_string();
	}
	truncate(body.trim(), 300)
}

fn truncate(text: &str, max: usize) -> String {
	if text.chars().count() <= max {
		text.to_string()
	} else {
		format!("{}…", text.chars().take(max).collect::<String>())
	}
}

/// Reads a text response body, logging a non-success status with the raw
/// body and useful response headers server-side before returning the
/// client-safe error.
async fn read_provider_body(
	context: &str,
	base_url: &str,
	response: reqwest::Response,
) -> Result<String> {
	if !response.status().is_success() {
		return Err(log_rejection(context, base_url, response).await);
	}
	response.text().await.map_err(|e| Error::Provider(format!("{context} body: {e}")))
}

/// Logs what the provider actually said (raw body, headers, status) and
/// returns the client-safe error carrying only `extract_error_message`. The
/// full envelope — code, param, upstream detail, request id — stays in the
/// log, where the admin can see why a request was rejected.
async fn log_rejection(context: &str, base_url: &str, response: reqwest::Response) -> Error {
	let status = response.status();
	let headers = error_headers(response.headers());
	let body = response.text().await.unwrap_or_default();
	tracing::error!(
		base_url = %base_url,
		status = status.as_u16(),
		headers = %headers,
		body = ?truncate(body.trim(), LOG_BODY_LIMIT),
		"{context} rejected by provider"
	);
	Error::Provider(format!("{context} failed ({status}): {}", extract_error_message(&body)))
}

/// Response headers worth keeping on a failed provider call: request/trace
/// ids and throttling hints. Cookies and auth headers never make it here.
fn error_headers(headers: &reqwest::header::HeaderMap) -> String {
	headers
		.iter()
		.filter(|(name, _)| {
			name.as_str().starts_with("x-")
				|| matches!(name.as_str(), "cf-ray" | "retry-after" | "server")
		})
		.map(|(name, value)| format!("{name}: {}", value.to_str().unwrap_or("<non-utf8>")))
		.collect::<Vec<_>>()
		.join("; ")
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
			"tool_call_id": m.tool_call_id.as_deref().ok_or_else(|| {
				Error::Provider("tool message without tool_call_id".to_string())
			})?,
			// text-only results stay a string (accepted everywhere); image
			// results (view_image) become a part array, which routers map to
			// the underlying provider's image-in-tool-result shape
			"content": match &m.content {
				p::ChatContent::Text(text) => json!(text),
				p::ChatContent::Multimodal(parts) => {
					json!(parts.iter().map(content_part_body).collect::<Vec<_>>())
				},
			},
		}),
	})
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

		let response = builder.send().await.map_err(|e| {
			Error::Provider(format!(
				"chat completions request: cannot reach {}: {e}",
				self.base_url
			))
		})?;
		if !response.status().is_success() {
			return Err(log_rejection("chat completions", &self.base_url, response).await);
		}

		let (tx, rx) = tokio::sync::mpsc::channel::<p::ProviderEvent>(32);
		tokio::spawn(stream_sse(response, tx));
		Ok(ReceiverStream::new(rx).boxed())
	}
}

/// Reads the SSE body, maps each frame to our events and sends them.
/// Text deltas pass through; tool-call fragments are accumulated (and emitted
/// as `ToolDelta` for the UI) so the terminal `Done` carries them assembled.
async fn stream_sse(response: reqwest::Response, tx: tokio::sync::mpsc::Sender<p::ProviderEvent>) {
	let mut stream = response.bytes_stream();
	let mut frames = SseFrames::default();
	let mut state = ParseState::default();

	while let Some(chunk) = stream.next().await {
		let Ok(bytes) = chunk else {
			let e = chunk.unwrap_err();
			let _ = tx.send(p::ProviderEvent::Error(format!("chat completions stream: {e}"))).await;
			return;
		};
		if send_frames(frames.push(&bytes), &mut state, &tx).await {
			return;
		}
	}

	// Some providers close the stream without a final blank line or event.
	if send_frames(frames.finish(), &mut state, &tx).await {
		return;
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

/// Sends the events of complete frames. Returns true when the stream is over.
async fn send_frames(
	frames: Vec<String>,
	state: &mut ParseState,
	tx: &tokio::sync::mpsc::Sender<p::ProviderEvent>,
) -> bool {
	for frame in &frames {
		if send_frame(frame, state, tx).await {
			return true;
		}
	}
	false
}

/// Parses one frame's `data:` lines into events and sends them. Returns true
/// when the stream is over: a terminal event went out, or the consumer is
/// gone and there is nothing left to stream to.
async fn send_frame(
	frame: &str,
	state: &mut ParseState,
	tx: &tokio::sync::mpsc::Sender<p::ProviderEvent>,
) -> bool {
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
			return true;
		}
		let Ok(v) = serde_json::from_str::<Value>(data) else {
			continue; // keep-alive frames or formats we don't care about
		};

		for event in map_frame(&v, state) {
			let terminal =
				matches!(&event, p::ProviderEvent::Done { .. } | p::ProviderEvent::Error(_));
			if matches!(&event, p::ProviderEvent::Error(_)) {
				tracing::error!(
					body = ?truncate(data, LOG_BODY_LIMIT),
					"provider error frame in stream"
				);
			}
			if tx.send(event).await.is_err() {
				return true;
			}
			if terminal {
				return true;
			}
		}
	}
	false
}

/// Buffers raw SSE bytes and hands out complete frames. Bytes are held until
/// their terminator arrives, so a multi-byte character cut across two chunks
/// is never decoded on its own.
#[derive(Debug, Default)]
struct SseFrames {
	buf: Vec<u8>,
}

impl SseFrames {
	/// Adds a chunk and returns every frame it completes.
	fn push(&mut self, chunk: &[u8]) -> Vec<String> {
		self.buf.extend_from_slice(chunk);
		let mut frames = Vec::new();
		while let Some((end, sep_len)) = frame_end(&self.buf) {
			frames.push(String::from_utf8_lossy(&self.buf[..end]).into_owned());
			self.buf.drain(..end + sep_len);
		}
		frames
	}

	/// The frame still in the buffer when the body ends, if any.
	fn finish(&mut self) -> Vec<String> {
		if self.buf.is_empty() {
			return Vec::new();
		}
		let frame = String::from_utf8_lossy(&self.buf).into_owned();
		self.buf.clear();
		vec![frame]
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

#[derive(Debug, Default)]
struct ParseState {
	/// Tool-call fragments by delta index, kept in call order: `None` slots
	/// are indexes we haven't seen a fragment for (parallel calls).
	calls: Vec<Option<PartialCall>>,
	finish_reason: Option<p::FinishReason>,
	/// A terminal event was already emitted for this stream.
	done: bool,
}

#[derive(Debug, Default)]
struct PartialCall {
	id: String,
	name: String,
	arguments: String,
}

impl PartialCall {
	/// The call as assembled so far, for the UI's running-tool state.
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
}

impl ParseState {
	fn fragment(&mut self, index: usize) -> &mut PartialCall {
		if index >= self.calls.len() {
			self.calls.resize_with(index + 1, || None);
		}
		self.calls[index].get_or_insert_with(PartialCall::default)
	}

	/// Merges one streamed tool-call fragment into its slot (the first chunk
	/// carries id + name, later chunks append argument fragments) and returns
	/// the call as assembled so far.
	fn absorb(&mut self, tc: &Value) -> p::ToolCall {
		let index = tc["index"].as_u64().unwrap_or_default() as usize;
		let entry = self.fragment(index);
		if let Some(id) = tc["id"].as_str() {
			entry.id = id.to_string();
		}
		if let Some(name) = tc["function"]["name"].as_str() {
			entry.name.push_str(name);
		}
		if let Some(args) = tc["function"]["arguments"].as_str() {
			entry.arguments.push_str(args);
		}
		entry.snapshot(index)
	}

	fn assemble(&mut self) -> Vec<p::ToolCall> {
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
}

fn map_frame(v: &Value, state: &mut ParseState) -> Vec<p::ProviderEvent> {
	// Provider-side errors arrive as a frame with an `error` object instead of
	// choices (OpenRouter does this mid-stream).
	if let Some(err) = v.get("error") {
		state.done = true;
		let message = err
			.get("message")
			.and_then(Value::as_str)
			.map(str::to_string)
			.unwrap_or_else(|| err.to_string());
		return vec![p::ProviderEvent::Error(message)];
	}

	let choice = &v["choices"][0];
	let delta = &choice["delta"];
	let mut events = Vec::new();

	if let Some(t) = delta["content"].as_str() {
		events.push(p::ProviderEvent::Delta(t.to_string()));
	}
	// OpenRouter names it `reasoning`, OpenAI o-series `reasoning_content`.
	if let Some(t) = delta["reasoning"].as_str().or_else(|| delta["reasoning_content"].as_str()) {
		events.push(p::ProviderEvent::ReasoningDelta(t.to_string()));
	}

	// Tool-call fragments: the first chunk carries id + name, later chunks
	// append argument fragments; merge by index.
	if let Some(parts) = delta["tool_calls"].as_array() {
		for tc in parts {
			// The call so far goes to the UI (running-tool state); the tool
			// loop only consumes the assembled calls in `Done`.
			events.push(p::ProviderEvent::ToolDelta(state.absorb(tc)));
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
	events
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
