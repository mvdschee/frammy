use crate::{
	Error, ProviderError, Result,
	core::{
		handlers::{
			providers::keys as provider_keys, settings::instance_settings,
			usage as usage_accounting,
		},
		models::{
			auth::UserId,
			config::LocalModelsUrl,
			model_verification::{ModelVerification, VerificationStatus},
			providers::keys::ProviderId,
			settings::{AllowedModel, MAX_VERIFY_MODELS, ZeroRetention},
			usage::TaskType,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::providers::{self, ChatRequest, Provider, ProviderEvent},
};
use futures_util::StreamExt;
use std::sync::Arc;

/// Verifies each `model` on `provider` with one minimal chat request, using
/// the requester's own key and their zero-retention preference, so the result
/// matches what real traffic will get. Results are upserted and returned.
///
/// Requests run serially: a provider hiccup then delays the next test instead
/// of hammering the API concurrently.
pub async fn verify_models(
	db: Arc<Database>,
	user_id: UserId,
	provider: &ProviderId,
	models: Vec<AllowedModel>,
	local_models_url: Option<LocalModelsUrl>,
) -> Result<Vec<ModelVerification>> {
	let mut results = Vec::new();
	if models.is_empty() {
		return Ok(results);
	}
	if models.len() > MAX_VERIFY_MODELS {
		return Err(Error::Chat(format!(
			"at most {MAX_VERIFY_MODELS} models may be verified per request"
		)));
	}

	let zero_retention = instance_settings::provider_zero_retention(&db, provider)?;
	let api_key = provider_keys::load_key_or_empty(&db, user_id, provider)?;
	let registered =
		providers::RegisteredProvider::for_id(provider, &api_key, local_models_url.as_ref())?;

	for model in models {
		let (verification, usage) =
			verify_one(&registered, provider, model.clone(), zero_retention).await;
		tracing::debug!(
			"model verification {provider}/{}: {}",
			verification.model,
			verification.status.as_str()
		);

		db.execute(
			schemas::MODEL_VERIFICATIONS_UPSERT,
			vec![
				DbValue::Text(user_id.to_string()),
				DbValue::Text(provider.to_string()),
				DbValue::Text(verification.model.to_string()),
				DbValue::Text(verification.status.as_str().to_string()),
				DbValue::from_option_text(verification.detail.clone()),
				DbValue::Text(verification.verified_at.to_rfc3339()),
			],
		)?;
		if let Some(usage) = usage
			&& let Err(e) = usage_accounting::record_task_usage(
				&db,
				user_id,
				provider,
				&model,
				TaskType::Verification,
				&usage,
			) {
			tracing::warn!("record verification usage ({provider}): {e}");
		}
		results.push(verification);
	}

	Ok(results)
}

/// Stored results for a provider, as last verified.
pub fn list_verifications(
	db: &Database,
	user_id: UserId,
	provider: &ProviderId,
) -> Result<Vec<ModelVerification>> {
	db.get_records(
		schemas::MODEL_VERIFICATIONS_LIST_BY_PROVIDER,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(provider.to_string())],
	)
}

/// One test request: a tiny user message, no tools, no effort override. The
/// stream is read until its terminal event. Returns the verification plus
/// the usage the provider reported, for the usage ledger.
async fn verify_one(
	registered: &providers::RegisteredProvider,
	provider: &ProviderId,
	model: AllowedModel,
	zero_retention: ZeroRetention,
) -> (ModelVerification, Option<providers::Usage>) {
	let request = ChatRequest {
		model: model.to_string(),
		messages: vec![verify_message()],
		tools: Vec::new(),
		effort: None,
		zero_retention,
		session_id: None,
	};

	let mut stream = match registered.stream_chat(request).await {
		Ok(stream) => stream,
		Err(e) => {
			tracing::debug!("model verification {provider}/{} failed: {}", model, e.label());
			return (verification_from_error(provider, model, &e), None);
		},
	};

	while let Some(event) = stream.next().await {
		match event {
			ProviderEvent::Done {
				usage,
				..
			} => {
				return (
					ModelVerification::new(provider, model, VerificationStatus::Ok, None),
					usage,
				);
			},
			ProviderEvent::Error(error) => {
				return (verification_from_provider_error(provider, model, error), None);
			},
			ProviderEvent::Delta(_)
			| ProviderEvent::ReasoningDelta(_)
			| ProviderEvent::ToolDelta(_) => {},
		}
	}

	// Stream ended without a terminal event: treat as a transport failure.
	(
		ModelVerification::new(
			provider,
			model,
			VerificationStatus::Error,
			Some("provider stream ended without a result".to_string()),
		),
		None,
	)
}

/// Maps a typed provider failure to a verification result. A zero-retention
/// refusal gets its own status; every other failure stores only the generic
/// safe message, never raw provider body or echoed request text.
fn verification_from_provider_error(
	provider: &ProviderId,
	model: AllowedModel,
	error: ProviderError,
) -> ModelVerification {
	match error {
		ProviderError::ZeroRetentionUnsupported => {
			ModelVerification::new(provider, model, VerificationStatus::ZdrUnsupported, None)
		},
		other => ModelVerification::new(
			provider,
			model,
			VerificationStatus::Error,
			Some(other.client_message().to_string()),
		),
	}
}

/// Maps a start error (which may be a non-provider error such as a missing
/// key) to a safe verification detail.
fn verification_from_error(
	provider: &ProviderId,
	model: AllowedModel,
	error: &Error,
) -> ModelVerification {
	match error {
		Error::Provider(error) => verification_from_provider_error(provider, model, *error),
		_ => ModelVerification::new(
			provider,
			model,
			VerificationStatus::Error,
			Some("provider request failed".to_string()),
		),
	}
}

/// The single user message every verification request sends.
fn verify_message() -> providers::ChatMessage {
	providers::ChatMessage::user("Reply with the single word: OK")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn verification_classifies_zero_retention_by_type_and_scrubs_details() {
		let provider = ProviderId::try_new("runware").expect("provider id");
		let model = AllowedModel::try_new("m").expect("model id");

		let zdr = verification_from_provider_error(
			&provider,
			model.clone(),
			ProviderError::ZeroRetentionUnsupported,
		);
		assert_eq!(zdr.status, VerificationStatus::ZdrUnsupported);
		assert_eq!(zdr.detail, None);

		let failed =
			verification_from_provider_error(&provider, model, ProviderError::Authentication);
		assert_eq!(failed.status, VerificationStatus::Error);
		assert_eq!(failed.detail.as_deref(), Some("provider authentication failed"));
	}
}
