//! User-settings handlers: get and update the per-user settings document.

use crate::{
	core::{
		handlers::settings::user_settings as core_settings,
		models::{auth::Claims, user_settings::UserSettings},
	},
	services::web::{HttpServerState, extractors::AppJson, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::State,
	http::StatusCode,
	response::{IntoResponse, Response},
};

/// GET /api/v1/user/settings — the account's own settings document. The
/// model to start new conversations on is resolved by the client from the
/// user's pick or, when there is none, the admin's instance default.
pub async fn get_user_settings_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/user/settings");

	match core_settings::get_user_settings(&state.db, claims.sub) {
		Ok(settings) => Json(settings).into_response(),
		Err(e) => map_error(e),
	}
}

/// PUT /api/v1/user/settings — full replace of the account's settings
/// document, so every device starts on it. Open to all authenticated users:
/// the pick is personal, unlike the admin's instance-wide `/settings`.
pub async fn update_user_settings_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(settings): AppJson<UserSettings>,
) -> Response {
	tracing::trace!("PUT /api/v1/user/settings");

	match core_settings::update_user_settings(&state.db, claims.sub, &settings) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}
