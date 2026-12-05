use crate::{
	core::{
		handlers::providers as core_providers,
		models::{
			auth::Claims,
			providers::{ProviderApiKey, ProviderId},
		},
	},
	services::web::{HttpServerState, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::State,
	http::StatusCode,
	response::{IntoResponse, Response},
};
use serde::Deserialize;

// no Debug: the payload carries a secret
#[derive(Clone, Deserialize)]
pub struct ProviderKeyPayload {
	pub api_key: String,
}

pub async fn set_key_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	axum::extract::Path(provider): axum::extract::Path<ProviderId>,
	Json(payload): Json<ProviderKeyPayload>,
) -> Response {
	tracing::trace!("PUT /api/v1/providers/{provider}/key");

	match core_providers::set_key(
		&state.db,
		&state.cache,
		claims.sub,
		&provider,
		&ProviderApiKey::new(payload.api_key),
	) {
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

	match core_providers::delete_key(&state.db, &state.cache, claims.sub, &provider) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}
