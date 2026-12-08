use crate::{
	core::{
		handlers::model_verification as core_verification,
		handlers::provider_settings as core_settings,
		models::{
			auth::Claims,
			provider_settings::{AllowedModel, ModelVerification},
			providers::ProviderId,
			settings::Settings,
		},
	},
	services::web::{HttpServerState, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::State,
	response::{IntoResponse, Response},
};

/// GET /api/v1/settings — the user's whole settings document: the provider
/// configuration (enabled flags, zero retention, allowed models, compacting
/// model) plus the default model settings.
pub async fn get_settings_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/settings");

	match core_settings::get_settings(&state.db, claims.sub) {
		Ok(settings) => Json(settings).into_response(),
		Err(e) => map_error(e),
	}
}

/// PUT /api/v1/settings — full replace of the user's settings document
/// (provider configuration and default model settings).
pub async fn update_settings_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Json(settings): Json<Settings>,
) -> Response {
	tracing::trace!("PUT /api/v1/settings");

	match core_settings::update_settings(&state.db, &state.cache, claims.sub, &settings) {
		Ok(()) => axum::http::StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/providers/{provider}/models — live model list from the provider.
pub async fn list_models_handler(
	axum::extract::Path(provider): axum::extract::Path<ProviderId>,
) -> Response {
	tracing::trace!("GET /api/v1/providers/{provider}/models");

	match core_settings::list_models(&provider).await {
		Ok(models) => Json(models).into_response(),
		Err(e) => map_error(e),
	}
}

// --- Admin model verification ---

#[derive(Debug, serde::Deserialize)]
pub struct VerifyModelsPayload {
	pub models: Vec<AllowedModel>,
}

/// POST /api/v1/admin/providers/{provider}/verify — sends one minimal chat
/// request per model (admin's key, admin's zero-retention preference) and
/// returns the outcomes, which are also stored.
pub async fn verify_models_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	axum::extract::Path(provider): axum::extract::Path<ProviderId>,
	Json(payload): Json<VerifyModelsPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/admin/providers/{provider}/verify");

	match core_verification::verify_models(
		state.db.clone(),
		state.cache.clone(),
		claims.sub,
		&provider,
		payload.models,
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
	axum::extract::Path(provider): axum::extract::Path<ProviderId>,
) -> Response {
	tracing::trace!("GET /api/v1/admin/providers/{provider}/verify");

	match core_verification::list_verifications(&state.db, claims.sub, &provider) {
		Ok(results) => Json(results).into_response(),
		Err(e) => map_error(e),
	}
}
