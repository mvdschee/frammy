use super::adapters::OpenAiAdapter;
use crate::{
	Result,
	core::models::{config::LocalModelsUrl, providers::ProviderApiKey},
	services::providers as p,
};

// The keyless provider for the operator's own OpenAI-compatible server (LM
// Studio, Ollama, ...). Its base URL is deployment config: `Config::init`
// reads and validates `LOCAL_MODELS_URL`, the value flows through the server
// state and the core handlers into the constructor here — the provider never
// reads env itself. An empty key sends no bearer token.

/// Lists the models the local server currently offers. `/models` doubles as
/// the availability check the UI polls, so it needs no key and the default
/// parser suffices: both Ollama and LM Studio return standard `data[].id`.
pub async fn list_models(base_url: &LocalModelsUrl) -> Result<Vec<p::ModelInfo>> {
	OpenAiAdapter::new(base_url.as_str(), &ProviderApiKey::new(String::new())).list_models().await
}

pub struct LocalProvider {
	inner: OpenAiAdapter,
}

impl LocalProvider {
	pub fn new(base_url: &LocalModelsUrl) -> Self {
		Self {
			inner: OpenAiAdapter::new(base_url.as_str(), &ProviderApiKey::new(String::new())),
		}
	}
}

impl p::Provider for LocalProvider {
	async fn stream_chat(&self, request: p::ChatRequest) -> Result<p::ProviderStream> {
		self.inner.stream_chat(request).await
	}
}
