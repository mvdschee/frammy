//! Instance settings handlers: get and update the instance-level settings
//! document, plus model verification for allowed-model checks.

use crate::{
	core::{
		handlers::{
			chat::model_verification as core_verification, providers::keys as providers,
			settings::instance_settings as core_settings, usage as core_usage,
		},
		models::{
			auth::Claims,
			providers::keys::ProviderId,
			settings::{InstanceSettings, VerifyModelsPayload},
		},
	},
	services::web::{HttpServerState, extractors::AppJson, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::{Path, State},
	response::{IntoResponse, Response},
};

/// GET /api/v1/settings — the whole instance settings document: the provider
/// configuration (enabled flags, zero retention, allowed models, compacting
/// model) plus the default model settings. Same for every user; writes are
/// admin-only (see the admin routes).
pub async fn get_settings_handler(State(state): State<HttpServerState>) -> Response {
	tracing::trace!("GET /api/v1/settings");

	match core_settings::get_settings(&state.db) {
		Ok(settings) => Json(settings).into_response(),
		Err(e) => map_error(e),
	}
}

/// PUT /api/v1/settings — full replace of the instance settings document
/// (provider configuration and default model settings). Admin-only via the
/// admin route group.
pub async fn update_settings_handler(
	State(state): State<HttpServerState>,
	AppJson(settings): AppJson<InstanceSettings>,
) -> Response {
	tracing::trace!("PUT /api/v1/settings");

	match core_settings::update_settings(&state.db, &settings) {
		Ok(()) => axum::http::StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/providers/{provider}/models — live model list from the
/// provider. The caller's stored key is passed along for providers whose
/// listing is not public (Runware); the key value never leaves this call.
/// Read-only: pricing seeding is an explicit admin refresh action
/// (`POST /admin/providers/{provider}/models/refresh`).
pub async fn list_models_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(provider): Path<ProviderId>,
) -> Response {
	tracing::trace!("GET /api/v1/providers/{provider}/models");

	// A missing key is fine (public listings); a storage error is not — it
	// propagates instead of reading as "no key".
	let api_key = match providers::load_key_or_empty(&state.db, claims.sub, &provider) {
		Ok(api_key) => Some(api_key),
		Err(e) => return map_error(e),
	};
	match core_settings::list_models(&provider, api_key.as_ref(), state.local_models_url.as_ref())
		.await
	{
		Ok(models) => Json(models).into_response(),
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/admin/providers/{provider}/models/refresh — explicit admin
/// model-list refresh: fetches the live listing with the admin's key and
/// seeds the provider's selected models' published rates transactionally,
/// preserving manual overrides. Returns the fetched listing.
pub async fn refresh_models_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(provider): Path<ProviderId>,
) -> Response {
	tracing::trace!("POST /api/v1/admin/providers/{provider}/models/refresh");

	let api_key = match providers::load_key_or_empty(&state.db, claims.sub, &provider) {
		Ok(api_key) => api_key,
		Err(e) => return map_error(e),
	};
	let models = match core_settings::list_models(
		&provider,
		Some(&api_key),
		state.local_models_url.as_ref(),
	)
	.await
	{
		Ok(models) => models,
		Err(e) => return map_error(e),
	};

	let settings = match core_settings::get_settings(&state.db) {
		Ok(settings) => settings,
		Err(e) => return map_error(e),
	};
	let selected = settings
		.providers
		.iter()
		.find(|entry| entry.provider == provider)
		.map(|entry| entry.models.as_slice())
		.unwrap_or(&[]);

	if let Err(e) = core_usage::seed_pricing(&state.db, &provider, &models, selected) {
		return map_error(e);
	}

	Json(models).into_response()
}

// --- Admin model verification ---

/// POST /api/v1/admin/providers/{provider}/verify — sends one minimal chat
/// request per model (admin's key, admin's zero-retention preference) and
/// returns the outcomes, which are also stored.
pub async fn verify_models_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(provider): Path<ProviderId>,
	AppJson(payload): AppJson<VerifyModelsPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/admin/providers/{provider}/verify");

	match core_verification::verify_models(
		state.db.clone(),
		claims.sub,
		&provider,
		payload.into_models(),
		state.local_models_url.clone(),
	)
	.await
	{
		Ok(results) => Json(results).into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/admin/providers/{provider}/verify — stored verification
/// results, as last run.
pub async fn list_verifications_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(provider): Path<ProviderId>,
) -> Response {
	tracing::trace!("GET /api/v1/admin/providers/{provider}/verify");

	match core_verification::list_verifications(&state.db, claims.sub, &provider) {
		Ok(results) => Json(results).into_response(),
		Err(e) => map_error(e),
	}
}
