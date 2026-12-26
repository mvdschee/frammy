//! Project handlers: project CRUD and its shared folder's file listing and
//! serving.

use crate::{
	core::{
		handlers::project::projects as core_projects,
		models::{
			auth::Claims,
			project::projects::{CreateProjectPayload, ProjectId, UpdateProjectPayload},
		},
	},
	services::web::{HttpServerState, extractors::AppJson, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::{Path, State},
	http::{StatusCode, header},
	response::{IntoResponse, Response},
};

pub async fn create_project_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<CreateProjectPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/projects");

	match core_projects::create_project(&state.db, &state.data_dir, claims.sub, payload) {
		Ok(project) => (StatusCode::CREATED, Json(project)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn list_projects_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/projects");

	match core_projects::list_projects(&state.db, claims.sub) {
		Ok(list) => Json(list).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn get_project_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(project_id): Path<ProjectId>,
) -> Response {
	tracing::trace!("GET /api/v1/projects/{project_id}");

	match core_projects::get_project(&state.db, claims.sub, project_id) {
		Ok(project) => Json(project).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn update_project_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(project_id): Path<ProjectId>,
	AppJson(payload): AppJson<UpdateProjectPayload>,
) -> Response {
	tracing::trace!("PATCH /api/v1/projects/{project_id}");

	match core_projects::update_project(&state.db, claims.sub, project_id, payload) {
		Ok(project) => Json(project).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn delete_project_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(project_id): Path<ProjectId>,
) -> Response {
	tracing::trace!("DELETE /api/v1/projects/{project_id}");

	match core_projects::delete_project(&state.db, claims.sub, project_id) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/projects/{id}/files — the shared folder's files for the
/// project page. Ownership checked in core; unknown or foreign projects read
/// as not found.
pub async fn list_project_files_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(project_id): Path<ProjectId>,
) -> Response {
	tracing::trace!("GET /api/v1/projects/{project_id}/files");

	match core_projects::list_project_files(&state.db, &state.data_dir, claims.sub, project_id) {
		Ok(files) => Json(files).into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/projects/{id}/files/{*path} — serves one file from an owned
/// project's shared folder. Ownership, path validation, confinement and the
/// regular-file read live in core; every failure reads as 404.
pub async fn get_project_file_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path((project_id, raw_path)): Path<(ProjectId, String)>,
) -> Response {
	tracing::trace!("GET /api/v1/projects/{project_id}/files/{raw_path}");

	match core_projects::load_project_file(
		&state.db,
		&state.data_dir,
		claims.sub,
		project_id,
		&raw_path,
	) {
		Ok(file) => {
			let disposition = if file.media_type.inline_render() {
				"inline"
			} else {
				"attachment"
			};
			(
				[
					(header::CONTENT_TYPE, file.media_type.as_str().to_string()),
					(
						header::CONTENT_DISPOSITION,
						format!("{disposition}; filename=\"{}\"", file.filename),
					),
					(header::CACHE_CONTROL, "private, max-age=86400".to_string()),
				],
				file.bytes,
			)
				.into_response()
		},
		Err(e) => map_error(e),
	}
}
