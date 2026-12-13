use crate::{
	core::{
		handlers::memories as core_memories,
		models::{auth::Claims, memories::MemoryFile},
	},
	services::web::{HttpServerState, extractors::AppJson, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::{Path, State},
	http::StatusCode,
	response::{IntoResponse, Response},
};
use serde::Deserialize;

/// GET /api/v1/user/memories — the account's memory files with content;
/// one fetch feeds the settings UI.
pub async fn list_memories_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/user/memories");

	match core_memories::memories_dir(&state.data_dir, claims.sub)
		.and_then(|root| core_memories::list_memory_files(&root))
	{
		Ok(files) => Json(files).into_response(),
		Err(e) => map_error(e),
	}
}

#[derive(Debug, Deserialize)]
pub struct SaveMemoryPayload {
	pub content: String,
}

/// PUT /api/v1/user/memories/{*path} — creates or updates one memory file.
pub async fn save_memory_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(path): Path<String>,
	AppJson(payload): AppJson<SaveMemoryPayload>,
) -> Response {
	tracing::trace!("PUT /api/v1/user/memories/{path}");

	match core_memories::memories_dir(&state.data_dir, claims.sub)
		.and_then(|root| core_memories::write_memory_file(&root, &path, &payload.content))
	{
		Ok(file) => Json(file).into_response(),
		Err(e) => map_error(e),
	}
}

/// DELETE /api/v1/user/memories/{*path} — removes one memory file.
pub async fn delete_memory_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(path): Path<String>,
) -> Response {
	tracing::trace!("DELETE /api/v1/user/memories/{path}");

	match core_memories::memories_dir(&state.data_dir, claims.sub)
		.and_then(|root| core_memories::delete_memory_file(&root, &path))
	{
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}
