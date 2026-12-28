//! OpenRouter provider: the OpenAI-compatible adapter for the OpenRouter API.

use super::adapters::OpenAiAdapter;
use crate::{
	Error, ProviderError, Result, core::models::providers::keys::ProviderApiKey,
	services::providers as p,
};
use serde_json::json;

const BASE_URL: &str = "https://openrouter.ai/api/v1";

/// Lists the models OpenRouter offers. `/models` is public: no key needed,
/// so the adapter goes keyless. OpenRouter adds name, context length and
/// per-token pricing on top of the standard `id`; the hook extracts those.
pub async fn list_models() -> Result<Vec<p::ModelInfo>> {
	OpenAiAdapter::new(BASE_URL, &ProviderApiKey::new(String::new()))
		.with_model_parser(parse_model)
		.list_models()
		.await
}

fn parse_model(m: &serde_json::Value) -> Option<p::ModelInfo> {
	let entry: ModelsResponseEntry = serde_json::from_value(m.clone()).ok()?;
	Some(p::ModelInfo {
		id: entry.id,
		name: entry.name,
		context_length: entry.context_length.map(|c| c as u64),
		pricing: entry.pricing.and_then(|p| p.per_million()),
	})
}

#[derive(serde::Deserialize)]
struct ModelsResponseEntry {
	id: String,
	name: String,
	context_length: Option<f64>,
	pricing: Option<ModelsResponsePricing>,
}

#[derive(serde::Deserialize)]
struct ModelsResponsePricing {
	prompt: String,
	completion: String,
	input_cache_read: Option<String>,
	input_cache_write: Option<String>,
}

impl ModelsResponsePricing {
	/// Wire prices are per-token strings; normalize to USD per 1M tokens.
	fn per_million(&self) -> Option<p::ModelPricing> {
		let prompt: f64 = self.prompt.parse().ok()?;
		let completion: f64 = self.completion.parse().ok()?;
		let cache_read = self
			.input_cache_read
			.as_deref()
			.and_then(|s| s.parse().ok())
			.map(|p: f64| p * 1_000_000.0);
		let cache_write = self
			.input_cache_write
			.as_deref()
			.and_then(|s| s.parse().ok())
			.map(|p: f64| p * 1_000_000.0);
		if prompt == 0.0 && completion == 0.0 {
			return None; // free model
		}
		Some(p::ModelPricing {
			prompt: prompt * 1_000_000.0,
			completion: completion * 1_000_000.0,
			cache_read,
			cache_write,
		})
	}
}

pub struct OpenRouterProvider {
	inner: OpenAiAdapter,
}

impl OpenRouterProvider {
	/// `api_key` comes from the user's encrypted store, never from config.
	pub fn new(api_key: &ProviderApiKey) -> Self {
		Self {
			inner: OpenAiAdapter::new(BASE_URL, api_key).with_extra_body(|request| {
				// Zero retention: route only through ZDR endpoints; the
				// request fails rather than silently landing on a provider
				// that may train on it.
				request.zero_retention.value().then(|| json!({ "provider": { "zdr": true } }))
			}),
		}
	}
}

impl p::Provider for OpenRouterProvider {
	async fn stream_chat(&self, request: p::ChatRequest) -> Result<p::ProviderStream> {
		self.inner.stream_chat(request).await
	}

	async fn account_usage(&self, _api_key: &ProviderApiKey) -> Result<Option<p::AccountUsage>> {
		let value = self.inner.get_json("/key").await?;
		let data = value.get("data").unwrap_or(&value);

		let spent_raw =
			data["usage"].as_f64().ok_or(Error::Provider(ProviderError::InvalidResponse))?;

		let spent_total = p::SpentTotal::try_new(spent_raw)
			.map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;

		let limit = data["limit"]
			.as_f64()
			.map(p::SpendLimit::try_new)
			.transpose()
			.map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;

		Ok(Some(p::AccountUsage {
			balance: None,
			spent_total,
			spent_month: None,
			limit,
		}))
	}
}

#[cfg(test)]
#[path = "openrouter.test.rs"]
mod tests;
