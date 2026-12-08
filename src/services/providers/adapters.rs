use crate::{Error, Result, services::providers as p};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio_stream::wrappers::ReceiverStream;

/// Adapter for any OpenAI chat-completions-compatible endpoint
/// (OpenRouter, Groq, DeepSeek, Mistral, Ollama, vLLM, ...): one standard
/// wire format, only `base_url` and the key change. Built on raw reqwest +
/// hand-rolled SSE parsing, no SDK — proven by `prototypes/openai_compat_demo.rs`.
pub struct OpenAiAdapter {
	client: reqwest::Client,
	/// No trailing slash, e.g. `https://openrouter.ai/api/v1`.
	base_url: String,
	api_key: String,
	/// Provider-specific request extras, merged into the top-level JSON body
	/// (e.g. OpenRouter's ZDR routing preference).
	extra_body: Option<Box<ExtraBodyFn>>,
	/// Per-request headers for the chat call (e.g. Command Code's ZDR
	/// header). Not applied to `/models`, which stays keyless.
	extra_headers: Option<Box<ExtraHeadersFn>>,
	/// Turns a raw `/models` entry into a [`p::ModelInfo`]; provider-specific
	/// because only `id` is standardized.
	parse_model: Option<Box<ModelParserFn>>,
}

type ExtraBodyFn = dyn Fn(&p::ChatRequest) -> Option<Value> + Send + Sync;
type ExtraHeadersFn = dyn Fn(&p::ChatRequest) -> Vec<(String, String)> + Send + Sync;
type ModelParserFn = dyn Fn(&Value) -> Option<p::ModelInfo> + Send + Sync;

impl OpenAiAdapter {
	pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
		Self {
			client: reqwest::Client::new(),
			base_url: base_url.into(),
			api_key: api_key.into(),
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

	/// Lists the provider's models via `GET {base_url}/models` — part of the
	/// OpenAI-compatible standard, but only `data[].id` is guaranteed; richer
	/// metadata comes from the [`Self::with_model_parser`] hook.
	pub async fn list_models(&self) -> Result<Vec<p::ModelInfo>> {
		let mut builder = self.client.get(format!("{}/models", self.base_url));
		if !self.api_key.is_empty() {
			builder = builder.bearer_auth(&self.api_key);
		}
		let body = builder
			.send()
			.await
			.map_err(|e| Error::Provider(format!("models request: {e}")))?
			.error_for_status()
			.map_err(|e| Error::Provider(format!("models status: {e}")))?
			.text()
			.await
			.map_err(|e| Error::Provider(format!("models body: {e}")))?;

		let parsed: Value = serde_json::from_str(&body)
			.map_err(|e| Error::Provider(format!("models parse: {e}")))?;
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
	let raw = body.trim();
	if raw.chars().count() <= 300 {
		raw.to_string()
	} else {
		format!("{}…", raw.chars().take(300).collect::<String>())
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
		p::ChatRole::System => json!({ "role": "system", "content": m.content }),
		p::ChatRole::User => json!({ "role": "user", "content": m.content }),
		p::ChatRole::Assistant => {
			let mut v = json!({ "role": "assistant", "content": m.content });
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
			"content": m.content,
		}),
	})
}

impl p::Provider for OpenAiAdapter {
	fn id(&self) -> &'static str {
		"openai-compat"
	}

	async fn stream_chat(&self, request: p::ChatRequest) -> Result<p::ProviderStream> {
		let body = self.build_body(&request)?;
		let mut builder =
			self.client.post(format!("{}/chat/completions", self.base_url)).json(&body);
		if !self.api_key.is_empty() {
			builder = builder.bearer_auth(&self.api_key);
		}
		if let Some(headers) = self.extra_headers.as_ref().map(|f| f(&request)) {
			for (name, value) in headers {
				builder = builder.header(name, value);
			}
		}

		let response = builder
			.send()
			.await
			.map_err(|e| Error::Provider(format!("chat completions request: {e}")))?;
		if !response.status().is_success() {
			let status = response.status();
			let text = response.text().await.unwrap_or_default();
			return Err(Error::Provider(format!(
				"chat completions failed ({status}): {}",
				extract_error_message(&text)
			)));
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
	let mut buf = String::new();
	let mut state = ParseState::default();

	while let Some(chunk) = stream.next().await {
		let Ok(bytes) = chunk else {
			let e = chunk.unwrap_err();
			let _ = tx.send(p::ProviderEvent::Error(format!("chat completions stream: {e}"))).await;
			return;
		};
		buf.push_str(&String::from_utf8_lossy(&bytes));

		while let Some(pos) = buf.find("\n\n") {
			let frame: String = buf.drain(..pos + 2).collect();
			for line in frame.lines() {
				let Some(data) = line.strip_prefix("data: ") else {
					continue; // `: OPENROUTER PROCESSING` style comments, empty lines
				};
				if data.trim() == "[DONE]" {
					continue;
				}
				let Ok(v) = serde_json::from_str::<Value>(data) else {
					continue; // keep-alive frames or formats we don't care about
				};

				for event in map_frame(&v, &mut state) {
					let terminal =
						matches!(event, p::ProviderEvent::Done { .. } | p::ProviderEvent::Error(_));
					if tx.send(event).await.is_err() {
						return; // consumer gone, nothing left to stream to
					}
					if terminal {
						return;
					}
				}
			}
		}
	}

	// Some providers close the stream without a final event.
	if !state.done {
		let _ = tx
			.send(p::ProviderEvent::Done {
				tool_calls: state.assemble(),
				finish_reason: state.finish_reason.take(),
			})
			.await;
	}
}

#[derive(Debug, Default)]
struct ParseState {
	/// Tool-call fragments by delta index, kept in call order: `None` slots
	/// are indexes we haven't seen a fragment for (parallel calls).
	calls: Vec<Option<PartialCall>>,
	finish_reason: Option<String>,
	/// A terminal event was already emitted for this stream.
	done: bool,
}

#[derive(Debug, Default)]
struct PartialCall {
	id: String,
	name: String,
	arguments: String,
}

impl ParseState {
	fn fragment(&mut self, index: usize) -> &mut PartialCall {
		if index >= self.calls.len() {
			self.calls.resize_with(index + 1, || None);
		}
		self.calls[index].get_or_insert_with(PartialCall::default)
	}

	fn assemble(&mut self) -> Vec<p::ToolCall> {
		self.calls
			.iter()
			.enumerate()
			.filter_map(|(index, call)| {
				let c = call.as_ref()?;
				Some(p::ToolCall {
					id: if c.id.is_empty() {
						format!("call_{index}")
					} else {
						c.id.clone()
					},
					name: c.name.clone(),
					// Providers normally stream at least "{}"; empty would
					// break the tool executor's JSON parse.
					arguments_json: if c.arguments.is_empty() {
						"{}".to_string()
					} else {
						c.arguments.clone()
					},
				})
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
			let index = tc["index"].as_u64().unwrap_or_default() as usize;
			let entry = state.fragment(index);
			if let Some(id) = tc["id"].as_str() {
				entry.id = id.to_string();
			}
			if let Some(name) = tc["function"]["name"].as_str() {
				entry.name.push_str(name);
			}
			if let Some(args) = tc["function"]["arguments"].as_str() {
				entry.arguments.push_str(args);
			}
			// Raw fragment for the UI ("calling <tool>…" state); the tool loop
			// only consumes the assembled calls in `Done`.
			events.push(p::ProviderEvent::ToolDelta(tc.clone()));
		}
	}

	if let Some(reason) = choice["finish_reason"].as_str() {
		state.finish_reason = Some(reason.to_string());
	}
	// `Done` is emitted once, after the stream closes ([DONE] or end of body).
	if choice["finish_reason"].is_string() && state.calls.is_empty() {
		state.done = true;
		// No tool calls: finish right away, don't wait for the provider to
		// close the stream.
		events.push(p::ProviderEvent::Done {
			tool_calls: Vec::new(),
			finish_reason: state.finish_reason.take(),
		});
	}
	events
}

#[cfg(test)]
#[path = "adapters.test.rs"]
mod tests;
