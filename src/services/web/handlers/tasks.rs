//! Background task handlers: the admin run log.

use crate::{
	core::handlers::tasks,
	services::web::{HttpServerState, middleware::map_error},
};
use axum::{
	Json,
	extract::State,
	response::{IntoResponse, Response},
};

/// GET /api/v1/admin/tasks/runs — every job's last tick and the newest
/// per-account runs, newest first.
pub async fn admin_task_runs_handler(State(state): State<HttpServerState>) -> Response {
	tracing::trace!("GET /api/v1/admin/tasks/runs");

	match tasks::admin_runs(&state.db) {
		Ok(runs) => Json(runs).into_response(),
		Err(e) => map_error(e),
	}
}
