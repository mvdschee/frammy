//! Runware provider: the OpenAI-compatible adapter for the Runware API.

use super::adapters::OpenAiAdapter;
use crate::{
	Error, ProviderError, Result, core::models::providers::keys::ProviderApiKey,
	services::providers as p,
};

const BASE_URL: &str = "https://api.runware.ai/v1";

/// Lists the models Runware offers on its OpenAI-compatible endpoint.
/// `/models` needs the account key (unlike the other providers' public
/// listings), so the request carries the user's key. Only `id` is
/// guaranteed; `name` falls back to the id.
pub async fn list_models(api_key: &ProviderApiKey) -> Result<Vec<p::ModelInfo>> {
	OpenAiAdapter::new(BASE_URL, api_key).with_model_parser(parse_model).list_models().await
}

fn parse_model(m: &serde_json::Value) -> Option<p::ModelInfo> {
	let id = m["id"].as_str()?;
	Some(p::ModelInfo {
		id: id.to_string(),
		name: m["name"].as_str().unwrap_or(id).to_string(),
		context_length: m["context_length"].as_u64(),
		pricing: None,
	})
}

pub struct RunwareProvider {
	inner: OpenAiAdapter,
}

impl RunwareProvider {
	/// `api_key` comes from the user's encrypted store, never from config.
	/// Zero retention: Runware's OpenAI-compatible endpoint has no documented
	/// ZDR switch, so a request that asks for zero retention is refused before
	/// any network activity instead of silently sending data without it.
	pub fn new(api_key: &ProviderApiKey) -> Self {
		Self {
			inner: OpenAiAdapter::new(BASE_URL, api_key),
		}
	}
}

impl p::Provider for RunwareProvider {
	async fn stream_chat(&self, request: p::ChatRequest) -> Result<p::ProviderStream> {
		if request.zero_retention.value() {
			return Err(Error::Provider(ProviderError::ZeroRetentionUnsupported));
		}
		self.inner.stream_chat(request).await
	}

	async fn account_usage(&self, _api_key: &ProviderApiKey) -> Result<Option<p::AccountUsage>> {
		// Runware's API is a task array; `accountManagement getDetails`
		// reports the balance plus rolling usage.
		let body = serde_json::json!([{
			"taskType": "accountManagement",
			"taskUUID": uuid::Uuid::new_v4().to_string(),
			"operation": "getDetails",
		}]);
		let value = self.inner.post_json(&body).await?;
		let entry = value["data"]
			.as_array()
			.and_then(|data| data.first())
			.ok_or(Error::Provider(ProviderError::InvalidResponse))?;
		let spent_raw = entry["usage"]
			.as_f64()
			.or_else(|| entry["totalUsage"].as_f64())
			.or_else(|| entry["spent"].as_f64())
			.unwrap_or(0.0);
		let spent_total = p::SpentTotal::try_new(spent_raw)
			.map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;
		let balance = entry["balance"]
			.as_f64()
			.map(p::AccountBalance::try_new)
			.transpose()
			.map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;
		let spent_month = entry["monthlyUsage"]
			.as_f64()
			.or_else(|| entry["rollingUsage"].as_f64())
			.map(p::SpentMonth::try_new)
			.transpose()
			.map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;
		let limit = entry["limit"]
			.as_f64()
			.map(p::SpendLimit::try_new)
			.transpose()
			.map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;
		Ok(Some(p::AccountUsage {
			balance,
			spent_total,
			spent_month,
			limit,
		}))
	}
}

#[cfg(test)]
#[path = "runware.test.rs"]
mod tests;
