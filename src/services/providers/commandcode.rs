//! Command Code provider: the OpenAI-compatible adapter for the Command Code
//! API.

use super::adapters::OpenAiAdapter;
use crate::{Result, core::models::providers::keys::ProviderApiKey, services::providers as p};

const BASE_URL: &str = "https://api.commandcode.ai/provider/v1";

/// Lists the models the Command Code Provider API offers. `/models` is
/// public: no key needed, so the adapter goes keyless. Entries carry `name`,
/// `context_length` and `supported_endpoints` but no pricing; Claude-family
/// models answer only on the Anthropic `/messages` wire, which the OpenAI
/// adapter cannot speak, so entries without `/chat/completions` are skipped.
pub async fn list_models() -> Result<Vec<p::ModelInfo>> {
	OpenAiAdapter::new(BASE_URL, &ProviderApiKey::new(String::new()))
		.with_model_parser(parse_model)
		.list_models()
		.await
}

fn parse_model(m: &serde_json::Value) -> Option<p::ModelInfo> {
	let entry: ModelsResponseEntry = serde_json::from_value(m.clone()).ok()?;
	if !entry.supported_endpoints.iter().any(|e| e == "/chat/completions") {
		return None;
	}
	Some(p::ModelInfo {
		id: entry.id,
		name: entry.name,
		context_length: entry.context_length.map(|c| c as u64),
		pricing: None,
	})
}

#[derive(serde::Deserialize)]
struct ModelsResponseEntry {
	id: String,
	name: String,
	context_length: Option<f64>,
	#[serde(default)]
	supported_endpoints: Vec<String>,
}

pub struct CommandCodeProvider {
	inner: OpenAiAdapter,
}

impl CommandCodeProvider {
	/// `api_key` comes from the user's encrypted store, never from config.
	pub fn new(api_key: &ProviderApiKey) -> Self {
		Self {
			inner: OpenAiAdapter::new(BASE_URL, api_key).with_extra_headers(chat_headers),
		}
	}
}

/// Per-request chat headers. Zero retention: `x-cmd-zdr` routes only through
/// ZDR-capable upstreams; the request fails (422) rather than silently
/// landing on a provider that may train on it. And when the request carries
/// one, the session id Command Code uses to group a conversation's requests.
fn chat_headers(request: &p::ChatRequest) -> Vec<(String, String)> {
	request
		.zero_retention
		.value()
		.then(|| ("x-cmd-zdr".to_string(), "1".to_string()))
		.into_iter()
		.chain(
			request.session_id.iter().map(|id| ("CommandCode-Session-Id".to_string(), id.clone())),
		)
		.collect()
}

impl p::Provider for CommandCodeProvider {
	async fn stream_chat(&self, request: p::ChatRequest) -> Result<p::ProviderStream> {
		self.inner.stream_chat(request).await
	}
}

#[cfg(test)]
#[path = "commandcode.test.rs"]
mod tests;
