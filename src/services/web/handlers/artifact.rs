use crate::{
	core::{
		handlers::artifact::artifacts as core_artifacts,
		models::{
			artifact::artifacts::{ArtifactId, CreateArtifactPayload, UpdateArtifactPayload},
			auth::Claims,
		},
	},
	services::web::{
		HttpServerState,
		extractors::AppJson,
		middleware::{PreviewFrame, map_error},
	},
};
use axum::{
	Extension, Json,
	extract::{Path, State},
	http::{StatusCode, header},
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

/// The preview route: serves one artifact file inline with its real content
/// type and `no-store` (cache-busting queries are ignored). Empty path serves
/// `index.html`; ownership and path confinement live in core, and every file
/// failure reads as 404. Marked with [`PreviewFrame`] so `security_headers`
/// drops `X-Frame-Options` and sends the preview CSP for this route only.
pub async fn get_artifact_preview_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path((artifact_id, raw_path)): Path<(ArtifactId, String)>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts/{artifact_id}/preview");

	serve_preview(&state, claims, artifact_id, &raw_path)
}

/// The empty-path preview (`/preview` and `/preview/` serve `index.html`):
/// the wildcard route only matches one or more path segments.
pub async fn get_artifact_preview_index_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts/{artifact_id}/preview");

	serve_preview(&state, claims, artifact_id, "")
}

fn serve_preview(
	state: &HttpServerState,
	claims: Claims,
	artifact_id: ArtifactId,
	raw_path: &str,
) -> Response {
	let response = match core_artifacts::load_preview_file(
		&state.db,
		&state.data_dir,
		claims.sub,
		artifact_id,
		raw_path,
	) {
		Ok(file) => (
			[
				(header::CONTENT_TYPE, file.media_type.as_str().to_string()),
				(header::CACHE_CONTROL, "no-store".to_string()),
			],
			file.bytes,
		)
			.into_response(),
		Err(e) => map_error(e),
	};

	preview_response(response)
}

/// Marks a response as coming from the frameable preview route (see
/// [`PreviewFrame`]).
fn preview_response(mut response: Response) -> Response {
	response.extensions_mut().insert(PreviewFrame);
	response
}

#[cfg(test)]
#[path = "artifact.test.rs"]
mod tests;
