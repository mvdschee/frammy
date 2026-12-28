//! Shared HTTP adapter for search provider APIs: one client and one
//! POST-JSON helper, the counterpart of `services/providers/adapters.rs`
//! for single-shot request/response endpoints (no streaming).

use crate::{
	Error, ProviderError, Result,
	core::models::providers::keys::ProviderApiKey,
	services::providers::adapters::{
		classify_http_status, read_body_bounded, read_error_body, request_error,
	},
	utils::json_error_location,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{sync::LazyLock, time::Duration};

/// Upper bound on connecting to a search API.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Search and extract are single-shot requests (no streaming), so a whole
/// request timeout is safe here, unlike the SSE chat adapters: a slow page
/// extraction is not a failure, but it must end.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Bound on one search/extract JSON response body (a fetched page can be up
/// to the fetch character cap plus JSON escaping and envelope overhead).
const SEARCH_JSON_BODY_MAX_BYTES: usize = 8 * 1024 * 1024;

/// One client for every search request. A `reqwest::Client` owns a
/// connection pool and the TLS config; building one per request throws
/// both away. Built once; the outcome is kept as a `Result` because the
/// TLS backend can fail to initialise, and the request paths return it.
static CLIENT: LazyLock<std::result::Result<reqwest::Client, String>> = LazyLock::new(|| {
	reqwest::Client::builder()
		.connect_timeout(CONNECT_TIMEOUT)
		.timeout(REQUEST_TIMEOUT)
		.build()
		.map_err(|e| e.to_string())
});

/// POST-JSON adapter for any search provider's REST API: only the base URL
/// and the user's key change per instance; paths and bodies are per call.
/// `Clone` because the registered enum holding an adapter is `Clone`.
#[derive(Clone)]
pub struct JsonAdapter {
	/// The shared client, or why it could not be built (see [`CLIENT`]).
	client: std::result::Result<reqwest::Client, String>,
	/// No trailing slash, e.g. `https://api.tavily.com`.
	base_url: String,
	api_key: ProviderApiKey,
}

impl JsonAdapter {
	pub fn new(base_url: impl Into<String>, api_key: &ProviderApiKey) -> Self {
		Self {
			client: CLIENT.clone(),
			base_url: base_url.into(),
			api_key: api_key.clone(),
		}
	}

	/// The shared HTTP client. Errors only when it could not be built, in
	/// which case no request can be sent at all.
	fn client(&self) -> Result<&reqwest::Client> {
		self.client.as_ref().map_err(|_| Error::Provider(ProviderError::Transport))
	}

	/// POSTs one JSON body to `{base_url}{path}` with bearer auth and parses
	/// the JSON response. The body read is bounded and the response body is
	/// never logged or returned on failure: only the status and size are.
	pub async fn post_json<B: Serialize, R: DeserializeOwned>(
		&self,
		path: &str,
		body: &B,
	) -> Result<R> {
		let response = self
			.client()?
			.post(format!("{}{path}", self.base_url))
			.bearer_auth(self.api_key.expose())
			.json(body)
			.send()
			.await
			.map_err(request_error)?;

		let status = response.status();
		if !status.is_success() {
			let body = read_error_body(response).await;
			tracing::error!("{path} error response: {status}, {} bytes", body.len());
			return Err(Error::Provider(classify_http_status(status, false, &body)));
		}

		let body = read_body_bounded(response, SEARCH_JSON_BODY_MAX_BYTES).await?;
		let text =
			String::from_utf8(body).map_err(|_| Error::Provider(ProviderError::InvalidResponse))?;
		serde_json::from_str(&text).map_err(|e| {
			tracing::debug!("{path} parse at {}", json_error_location(&e));
			Error::Provider(ProviderError::InvalidResponse)
		})
	}
}
