use crate::{
	core::{
		handlers::artifact::artifacts as core_artifacts,
		models::{
			artifact::artifacts::{ArtifactId, CreateArtifactPayload, UpdateArtifactPayload},
			auth::Claims,
		},
	},
	services::web::{HttpServerState, extractors::AppJson, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::{Path, State},
	http::StatusCode,
	response::{IntoResponse, Response},
};

pub async fn create_artifact_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<CreateArtifactPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/artifacts");

	match core_artifacts::create_artifact(&state.db, &state.data_dir, claims.sub, payload) {
		Ok(artifact) => (StatusCode::CREATED, Json(artifact)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn list_artifacts_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts");

	match core_artifacts::list_artifacts(&state.db, claims.sub) {
		Ok(list) => Json(list).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn get_artifact_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts/{artifact_id}");

	match core_artifacts::get_artifact(&state.db, claims.sub, artifact_id) {
		Ok(artifact) => Json(artifact).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn update_artifact_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
	AppJson(payload): AppJson<UpdateArtifactPayload>,
) -> Response {
	tracing::trace!("PATCH /api/v1/artifacts/{artifact_id}");

	match core_artifacts::update_artifact(&state.db, claims.sub, artifact_id, payload) {
		Ok(artifact) => Json(artifact).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn delete_artifact_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
) -> Response {
	tracing::trace!("DELETE /api/v1/artifacts/{artifact_id}");

	match core_artifacts::delete_artifact(&state.db, claims.sub, artifact_id) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}
