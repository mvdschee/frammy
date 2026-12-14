//! System handlers: healthcheck and not-found fallback.

use crate::services::web::middleware::error_json;
use axum::{
	http::StatusCode,
	response::{IntoResponse, Response},
};

pub async fn healthcheck_handler() -> StatusCode {
	tracing::trace!("GET /healthcheck");
	StatusCode::OK
}

/// JSON 404 for every unmatched `/api/v1` path. Without it the SPA fallback
/// answers unknown API paths with `index.html` and a 200.
pub async fn not_found_handler() -> Response {
	(StatusCode::NOT_FOUND, error_json("not found")).into_response()
}
