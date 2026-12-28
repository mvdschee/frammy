//! Memories handlers: list, import, export, save, and delete user memories.

use crate::{
	core::{
		handlers::{
			memory::{memories as core_memories, memory_extract},
			storage::UserStorage,
		},
		models::{
			auth::Claims,
			memory::memories::{ImportMemoriesPayload, MemoryFile, MemoryPath, SaveMemoryPayload},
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

/// PUT /api/v1/user/memories/{*path} — creates or updates one memory file.
pub async fn save_memory_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(path): Path<String>,
	AppJson(payload): AppJson<SaveMemoryPayload>,
) -> Response {
	tracing::trace!("PUT /api/v1/user/memories/{path}");

	match UserStorage::for_user(&state.data_dir, claims.sub).and_then(|storage| {
		MemoryPath::try_new(&path)
			.and_then(|path| core_memories::write_memory_file(&storage, path, payload.content))
	}) {
		Ok(file) => Json(file).into_response(),
		Err(e) => map_error(e),
	}
}

/// DELETE /api/v1/user/memories/{*path} — moves one memory file to the
/// account's trash (undoable for the retention window).
pub async fn delete_memory_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(path): Path<String>,
) -> Response {
	tracing::trace!("DELETE /api/v1/user/memories/{path}");

	match UserStorage::for_user(&state.data_dir, claims.sub).and_then(|storage| {
		MemoryPath::try_new(&path)
			.and_then(|path| core_memories::delete_memory_file(&storage, path))
	}) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/user/memories/trashed — the account's trashed memory files
/// (the settings' "recently deleted" section).
pub async fn list_trashed_memories_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/user/memories/trashed");

	match core_memories::memories_dir(&state.data_dir, claims.sub)
		.and_then(|root| core_memories::list_trash(&root))
	{
		Ok(files) => Json(files).into_response(),
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/user/memories/restore — moves the newest trash copy of one
/// path back to its original place (the toast's undo action).
#[derive(serde::Deserialize)]
pub struct RestoreMemoryPayload {
	pub path: String,
}

pub async fn restore_memory_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<RestoreMemoryPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/user/memories/restore");

	match UserStorage::for_user(&state.data_dir, claims.sub).and_then(|storage| {
		MemoryPath::try_new(&payload.path)
			.and_then(|path| core_memories::restore_memory_file(&storage, path))
	}) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/user/memories/import — bulk import from another AI
/// provider's export: the client sends the picked markdown files, the
/// importer maps each path into the memory tree and writes what fits.
pub async fn import_memories_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<ImportMemoriesPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/user/memories/import ({} files)", payload.files().len());

	let files = payload.files();
	match UserStorage::for_user(&state.data_dir, claims.sub)
		.and_then(|storage| core_memories::import_memory_files(&storage, files))
	{
		Ok(report) => Json(report).into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/user/memories/export — the memory tree as a zip of markdown
/// files, served as an attachment download.
pub async fn export_memories_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/user/memories/export");

	match core_memories::memories_dir(&state.data_dir, claims.sub)
		.and_then(|root| core_memories::export_memory_zip(&root))
	{
		Ok(bytes) => {
			let headers = [
				(header::CONTENT_TYPE, "application/zip"),
				(header::CONTENT_DISPOSITION, "attachment; filename=\"memories.zip\""),
			];
			(headers, bytes).into_response()
		},
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/user/memories/runs — when the background memory extraction
/// last ran and last succeeded (the settings status line).
pub async fn memory_runs_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/user/memories/runs");

	match memory_extract::last_run(&state.db, claims.sub) {
		Ok(status) => Json(status).into_response(),
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/admin/memories/run — admin trigger: starts a manual memory
/// extraction pass over every account on its own task (sequential, due
/// cadence ignored) and returns 202; 409 when a pass is already running.
pub async fn run_memories_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("POST /api/v1/admin/memories/run");

	let ctx = memory_extract::MemoryContext {
		db: state.db.clone(),
		data_dir: state.data_dir.clone(),
		local_models_url: state.local_models_url.clone(),
	};
	match memory_extract::trigger_all(ctx, claims.sub) {
		Ok(()) => StatusCode::ACCEPTED.into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/admin/memories/runs — every account's background memory run
/// bookkeeping plus whether a pass is running right now.
pub async fn admin_memory_runs_handler(State(state): State<HttpServerState>) -> Response {
	tracing::trace!("GET /api/v1/admin/memories/runs");

	match memory_extract::admin_runs(&state.db) {
		Ok(runs) => Json(runs).into_response(),
		Err(e) => map_error(e),
	}
}
