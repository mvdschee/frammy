use crate::{
	core::{
		handlers::provider_settings as core_settings,
		models::{auth::Claims, provider_settings::InstanceSettings, providers::ProviderId},
	},
	services::web::{HttpServerState, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::State,
	response::{IntoResponse, Response},
};

/// GET /api/v1/providers/settings — enabled providers, zero-retention flags,
/// allowed models and the compacting model for the user.
pub async fn get_settings_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/providers/settings");

	match core_settings::get_settings(&state.db, claims.sub) {
		Ok(settings) => Json(settings).into_response(),
		Err(e) => map_error(e),
	}
}

/// PUT /api/v1/providers/settings — full replace of the user's provider
/// configuration (enabled flags, zero retention, allowed models).
pub async fn update_settings_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Json(settings): Json<InstanceSettings>,
) -> Response {
	tracing::trace!("PUT /api/v1/providers/settings");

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
