// Prototype: hand-rolled OpenAI chat-completions requests, no SDK.
// Proves the wire format any OpenAI-compatible provider follows
// (OpenRouter, Groq, DeepSeek, Mistral, Ollama, vLLM, ...):
//   POST {BASE_URL}/chat/completions with stream:true
//   SSE frames `data: {json}` terminated by `data: [DONE]`
// plus sending a local image as a base64 data-URI content part.
//
// Run with: cargo run --bin openai_compat_demo
// Env:
//   BASE_URL (default https://openrouter.ai/api/v1)
//   MODEL    (default openai/gpt-4o-mini)
//   API_KEY  (default OPENROUTER_API_KEY; not needed for local base urls)
//   IMAGE    (optional path to a jpg/png/webp/gif; prompt becomes image description)

use base64::Engine;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

const BASE_URL: &str = "https://openrouter.ai/api/v1";
const MODEL: &str = "openai/gpt-4o-mini";
const PROMPT: &str = "What time is it right now? Use the tool you have.";
const IMAGE_PROMPT: &str = "Describe this image.";
const MAX_TOOL_ROUNDS: usize = 3;

#[derive(Debug, Clone)]
struct PartialCall {
	id: String,
	name: String,
	arguments: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
	let base_url = std::env::var("BASE_URL").unwrap_or_else(|_| BASE_URL.to_string());
	let model = std::env::var("MODEL").unwrap_or_else(|_| MODEL.to_string());
	let api_key = std::env::var("API_KEY")
		.or_else(|_| std::env::var("OPENROUTER_API_KEY"))
		.unwrap_or_default();

	let mut messages = vec![match std::env::var("IMAGE").ok().filter(|p| !p.is_empty()) {
		Some(path) => {
			println!("image: {path}");
			json!({
				"role": "user",
				"content": [
					{ "type": "text", "text": IMAGE_PROMPT },
					{ "type": "image_url", "image_url": { "url": data_uri(Path::new(&path))? } },
				],
			})
		},
		None => json!({ "role": "user", "content": PROMPT }),
	}];

	// Tools only in text mode: many vision models don't support them.
	let tools = (messages[0]["content"].is_string()).then(|| {
		json!([{
			"type": "function",
			"function": {
				"name": "get_current_time",
				"description": "Returns the current local time as an ISO-8601 string.",
				"parameters": { "type": "object", "properties": {} },
			},
		}])
	});

	for _ in 0..MAX_TOOL_ROUNDS {
		let mut request = json!({ "model": model, "messages": messages, "stream": true });
		if let Some(tools) = &tools {
			request["tools"] = tools.clone();
		}

		let (text, tool_calls) = stream_once(&base_url, &api_key, &request).await?;

		if tool_calls.is_empty() {
			println!("\nmodel: {model} ({base_url})");
			println!("reply: {text}");
			return Ok(());
		}

		// Replay the assistant message with its tool calls, then the results.
		let mut assistant = json!({ "role": "assistant", "content": text });
		assistant["tool_calls"] = json!(tool_calls.iter().map(|c| json!({
			"id": c.id, "type": "function",
			"function": { "name": c.name, "arguments": c.arguments },
		})).collect::<Vec<_>>());
		messages.push(assistant);

		for call in &tool_calls {
			println!("tool call: {}({})", call.name, call.arguments);
			let result = execute_tool(&call.name)?;
			println!("  -> {result}");
			messages.push(json!({
				"role": "tool", "tool_call_id": call.id, "content": result,
			}));
		}
	}

	eprintln!("stopped after {MAX_TOOL_ROUNDS} tool-call rounds — model may be looping");
	std::process::exit(1);
}

/// One streamed completion: prints deltas live, returns the full text
/// and the tool calls assembled from their streamed fragments.
async fn stream_once(
	base_url: &str,
	api_key: &str,
	request: &Value,
) -> Result<(String, Vec<PartialCall>), Box<dyn std::error::Error>> {
	let client = reqwest::Client::new();
	let mut response = {
		let mut builder = client
			.post(format!("{base_url}/chat/completions"))
			.json(request);
		if !api_key.is_empty() {
			builder = builder.bearer_auth(api_key);
		}
		builder
			.send()
			.await?
			.error_for_status()
			.map_err(|e| {
				// The raw error body is the point of a prototype: print it verbatim.
				eprintln!("request failed: {e}");
				e
			})?
	};

	let mut text = String::new();
	let mut calls: HashMap<usize, PartialCall> = HashMap::new();
	let mut call_order: Vec<usize> = Vec::new();
	let mut buf = String::new();
	let mut stream = response.bytes_stream();

	while let Some(chunk) = stream.next().await {
		buf.push_str(&String::from_utf8_lossy(&chunk?));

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

				let choice = &v["choices"][0];
				let delta = &choice["delta"];

				if let Some(t) = delta["content"].as_str() {
					print!("{t}");
					text.push_str(t);
				}
				// OpenRouter names it `reasoning`, OpenAI o-series `reasoning_content`.
				if let Some(t) = delta["reasoning"]
					.as_str()
					.or_else(|| delta["reasoning_content"].as_str())
				{
					eprint!("{t}");
				}

				// Tool call fragments: first chunk carries id + name, later chunks
				// append argument fragments; merge by index.
				let Some(parts) = delta["tool_calls"].as_array() else {
					continue;
				};
				for tc in parts {
					let index = tc["index"].as_u64().unwrap_or_default() as usize;
					let entry = calls.entry(index).or_insert_with(|| {
						call_order.push(index);
						PartialCall {
							id: String::new(),
							name: String::new(),
							arguments: String::new(),
						}
					});
					if let Some(id) = tc["id"].as_str() {
						entry.id = id.to_string();
					}
					if let Some(name) = tc["function"]["name"].as_str() {
						entry.name.push_str(name);
					}
					if let Some(args) = tc["function"]["arguments"].as_str() {
						entry.arguments.push_str(args);
					}
				}
			}
		}
	}

	let tool_calls = call_order
		.into_iter()
		.filter_map(|i| calls.remove(&i))
		.collect();
	Ok((text, tool_calls))
}

fn data_uri(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
	let mime = match path.extension().and_then(|e| e.to_str()) {
		Some("jpg" | "jpeg") => "image/jpeg",
		Some("png") => "image/png",
		Some("webp") => "image/webp",
		Some("gif") => "image/gif",
		other => return Err(format!("unsupported image type {other:?}").into()),
	};
	let bytes = std::fs::read(path)?;
	Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn execute_tool(name: &str) -> Result<String, Box<dyn std::error::Error>> {
	match name {
		"get_current_time" => Ok(chrono::Local::now().to_rfc3339()),
		other => Err(format!("unknown tool: {other}").into()),
	}
}
