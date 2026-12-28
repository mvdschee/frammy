//! Background task handlers: the admin run log and manual triggers.

use crate::{
	core::handlers::tasks,
	services::web::{HttpServerState, middleware::map_error},
};
use axum::{
	Json,
	extract::{Path, State},
	http::StatusCode,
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

/// POST /api/v1/admin/tasks/{name}/run — admin trigger: wakes the job's loop
/// so its next pass starts now, or right after the pass in flight. 202; the
/// run log and tick list show it when it happens. 404 for an unknown job.
pub async fn run_task_handler(Path(name): Path<String>) -> Response {
	tracing::trace!("POST /api/v1/admin/tasks/{name}/run");

	match tasks::trigger(&name) {
		Ok(()) => StatusCode::ACCEPTED.into_response(),
		Err(e) => map_error(e),
	}
}
