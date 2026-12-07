use crate::{
	Result,
	core::{
		handlers::{auth::rate_limit, provider_settings, providers as provider_keys},
		models::{
			provider_settings::{AllowedModel, ModelVerification},
			providers::ProviderId,
		},
	},
	repository::{CacheRepository, Database, DbValue, schemas},
	services::providers::{self, ChatRequest, Provider, ProviderEvent},
};
use chrono::Utc;
use futures_util::StreamExt;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

const VERIFY_LIMIT: u32 = 10;
const VERIFY_WINDOW: Duration = Duration::from_secs(60);

/// Stored outcome of one model's test request.
#[derive(Debug)]
enum Verdict {
	Ok,
	/// The provider answered that no endpoint matches our data policy: the
	/// model cannot serve zero-retention traffic.
	ZdrUnsupported,
	Error(String),
}

/// Verifies each `model` on `provider` with one minimal chat request, using
/// the requester's own key and their zero-retention preference, so the result
/// matches what real traffic will get. Results are upserted and returned.
///
/// Requests run serially: a provider hiccup then delays the next test instead
/// of hammering the API concurrently.
pub async fn verify_models(
	db: Arc<Database>,
	cache: Arc<CacheRepository>,
	user_id: Uuid,
	provider: &ProviderId,
	models: Vec<AllowedModel>,
) -> Result<Vec<ModelVerification>> {
	rate_limit(&cache, &format!("model-verify:{user_id}"), VERIFY_LIMIT, VERIFY_WINDOW)?;

	let mut results = Vec::new();
	if models.is_empty() {
		return Ok(results);
	}

	let zero_retention =
		provider_settings::provider_zero_retention(&db, user_id, provider.as_str())?;
	let api_key = provider_keys::load_key(&db, user_id, provider)?;
	let registered = providers::RegisteredProvider::for_id(provider, &api_key)?;

	for model in models {
		let verdict = verify_one(&registered, model.as_str(), zero_retention).await;
		tracing::debug!("model verification {provider}/{model}: {verdict:?}");

		let (status, detail) = match &verdict {
			Verdict::Ok => ("ok", None),
			Verdict::ZdrUnsupported => ("zdr", None),
			Verdict::Error(message) => ("error", Some(message.clone())),
		};
		let verification = ModelVerification {
			provider: provider.clone(),
			model,
			status: status.to_string(),
			detail,
			verified_at: Utc::now().to_rfc3339(),
		};

		db.execute(
			schemas::MODEL_VERIFICATIONS_UPSERT,
			vec![
				DbValue::Text(user_id.to_string()),
				DbValue::Text(provider.to_string()),
				DbValue::Text(verification.model.to_string()),
				DbValue::Text(verification.status.clone()),
				DbValue::from_option_text(verification.detail.clone()),
				DbValue::Text(verification.verified_at.clone()),
			],
		)?;
		results.push(verification);
	}

	Ok(results)
}

/// Stored results for a provider, as last verified.
pub fn list_verifications(
	db: &Database,
	user_id: Uuid,
	provider: &ProviderId,
) -> Result<Vec<ModelVerification>> {
	db.get_records(
		schemas::MODEL_VERIFICATIONS_LIST_BY_PROVIDER,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(provider.to_string())],
	)
}

/// One test request: a tiny user message, no tools, no effort override. The
/// stream is collected until its terminal event.
async fn verify_one(
	registered: &providers::RegisteredProvider,
	model: &str,
	zero_retention: bool,
) -> Verdict {
	let request = ChatRequest {
		model: model.to_string(),
		messages: vec![verify_message()],
		tools: Vec::new(),
		effort: None,
		zero_retention,
	};

	let mut stream = match registered.stream_chat(request).await {
		Ok(stream) => stream,
		Err(e) => return Verdict::Error(e.to_string()),
	};

	while let Some(event) = stream.next().await {
		match event {
			ProviderEvent::Delta(_)
			| ProviderEvent::ReasoningDelta(_)
			| ProviderEvent::ToolDelta(_)
			| ProviderEvent::Title(_) => {},
			ProviderEvent::Done {
				..
			} => return Verdict::Ok,
			ProviderEvent::Error(message) => {
				return if message.to_lowercase().contains("data policy") {
					Verdict::ZdrUnsupported
				} else {
					Verdict::Error(message)
				};
			},
		}
	}

	// Stream ended without a terminal event: treat as a transport failure.
	Verdict::Error("provider stream ended without a result".to_string())
}

/// The single user message every verification request sends.
fn verify_message() -> providers::ChatMessage {
	providers::ChatMessage::user("Reply with the single word: OK")
}
