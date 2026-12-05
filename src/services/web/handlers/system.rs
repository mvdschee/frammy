use axum::http::StatusCode;

pub async fn healthcheck_handler() -> StatusCode {
	tracing::trace!("GET /healthcheck");
	StatusCode::OK
}
