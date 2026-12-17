//! Provider key handlers: set, delete, and status for per-provider API keys.

use crate::{
	core::{
		handlers::providers as core_providers,
		models::{
			auth::{Claims, ProviderKeyPayload},
			providers::{ProviderApiKey, ProviderId},
		},
	},
	services::web::{HttpServerState, extractors::AppJson, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::State,
	http::StatusCode,
	response::{IntoResponse, Response},
};

pub async fn set_key_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	axum::extract::Path(provider): axum::extract::Path<ProviderId>,
	AppJson(payload): AppJson<ProviderKeyPayload>,
) -> Response {
	tracing::trace!("PUT /api/v1/providers/{provider}/key");

	// The validated construction of a user-supplied key: non-empty.
	let api_key = match ProviderApiKey::try_new(&payload.api_key) {
		Ok(api_key) => api_key,
		Err(e) => return map_error(e),
	};

	match core_providers::set_key(&state.db, claims.sub, &provider, &api_key) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

/// Presence only: `[{"provider": "openrouter", "set": true}]`. The key value
/// itself is never returned.
pub async fn key_status_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/providers/keys");

	match core_providers::key_status(&state.db, claims.sub) {
		Ok(status) => Json(status).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn delete_key_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	axum::extract::Path(provider): axum::extract::Path<ProviderId>,
) -> Response {
	tracing::trace!("DELETE /api/v1/providers/{provider}/key");

	match core_providers::delete_key(&state.db, claims.sub, &provider) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}
