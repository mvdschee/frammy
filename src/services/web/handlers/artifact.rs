use crate::{
	Error,
	core::{
		handlers::artifact::{
			artifacts as core_artifacts, studio as core_studio, thumbnails as core_thumbnails,
		},
		models::{
			artifact::artifacts::{
				ArtifactId, ArtifactLinkPayload, BulkArtifactPayload, CreateArtifactPayload,
				UpdateArtifactPayload,
			},
			auth::{Claims, UserId},
		},
	},
	services::web::{
		HttpServerState,
		extractors::AppJson,
		middleware::{
			PreviewGrant, internal_error, map_error, preview_response, preview_token_cache_key,
		},
	},
};
use axum::{
	Extension, Json,
	extract::{Path, State},
	http::{StatusCode, header},
	response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::json;
use std::sync::Arc;
use tokio::task::spawn_blocking;

/// Card thumbnails are identifying previews, not accuracy displays: half a
/// day of browser caching is fine, so a stale card image is an accepted
/// trade-off for skipping repeated image requests.
const THUMBNAIL_CACHE_CONTROL: &str = "private, max-age=43200";

pub async fn create_artifact_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<CreateArtifactPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/artifacts");

	match core_artifacts::create_artifact(
		&state.db,
		&state.data_dir,
		&state.limits,
		claims.sub,
		payload,
	) {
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

/// GET /api/v1/artifacts/trashed — the account's soft-deleted artifacts (the
/// settings' "recently deleted" section).
pub async fn list_trashed_artifacts_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts/trashed");

	match core_artifacts::list_trashed_artifacts(&state.db, claims.sub) {
		Ok(list) => Json(list).into_response(),
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/artifacts/restore — undoes the soft delete of one id or a
/// batch (the toast's undo action). A shortfall means an id was unknown,
/// another user's, already live, or already purged (a stale undo): the client
/// must not re-insert a ghost card.
pub async fn restore_artifacts_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<BulkArtifactPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/artifacts/restore ({} ids)", payload.ids().len());

	let ids = payload.into_ids();
	match core_artifacts::restore_artifacts_bulk(&state.db, claims.sub, &ids) {
		Ok(count) if count == ids.len() => {
			(StatusCode::OK, Json(json!({ "count": count }))).into_response()
		},
		Ok(_) => map_error(Error::NotFound("artifact not found".to_string())),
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
		Ok(()) => match state.cache.delete(&preview_token_cache_key(artifact_id)) {
			Ok(()) => StatusCode::OK.into_response(),
			Err(e) => map_error(e),
		},
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/artifacts/{id}/links — links the target artifact into this
/// one (any kind, no self-link). An already-existing link is a no-op: the
/// response is the same as for a fresh link.
pub async fn add_artifact_link_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
	AppJson(payload): AppJson<ArtifactLinkPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/artifacts/{artifact_id}/links");

	match core_artifacts::add_artifact_link(&state.db, claims.sub, artifact_id, payload.to_id) {
		Ok(()) => StatusCode::NO_CONTENT.into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/artifacts/{id}/links — the artifact's live linked targets, in
/// link order.
pub async fn list_artifact_links_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts/{artifact_id}/links");

	match core_artifacts::list_artifact_links(&state.db, claims.sub, artifact_id) {
		Ok(list) => Json(list).into_response(),
		Err(e) => map_error(e),
	}
}

/// DELETE /api/v1/artifacts/{id}/links/{to_id} — removes one link. A foreign
/// or deleted source, or a link that does not exist, reads as not found.
pub async fn remove_artifact_link_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path((artifact_id, to_id)): Path<(ArtifactId, ArtifactId)>,
) -> Response {
	tracing::trace!("DELETE /api/v1/artifacts/{artifact_id}/links/{to_id}");

	match core_artifacts::remove_artifact_link(&state.db, claims.sub, artifact_id, to_id) {
		Ok(()) => StatusCode::NO_CONTENT.into_response(),
		Err(e) => map_error(e),
	}
}

#[derive(Serialize)]
struct PreviewTokenResponse {
	token: String,
}

/// Mints the short-lived preview token for the preview URL path. The token
/// rides in the path (not a cookie): the opaque-origin sandbox makes the
/// iframe's asset requests cross-site, and browsers such as Firefox omit even
/// `SameSite=None` cookies from those subresources.
pub async fn get_artifact_preview_token_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
) -> Response {
	tracing::trace!("POST /api/v1/artifacts/{artifact_id}/preview-token");

	match core_artifacts::mint_preview_token(&state.db, claims.sub, artifact_id, &state.jwt_secret)
	{
		Ok(minted) => {
			// Only the latest token id is live for this artifact.
			let stored = state.cache.set(
				&preview_token_cache_key(artifact_id),
				&minted.jti.to_string(),
				core_artifacts::PREVIEW_TOKEN_TTL_SECS as u64,
			);
			if let Err(e) = stored {
				return map_error(e);
			}
			Json(PreviewTokenResponse {
				token: minted.token.expose().to_string(),
			})
			.into_response()
		},
		Err(e) => map_error(e),
	}
}

/// Revokes this artifact's live preview token (the preview is hidden, the
/// page left, or the browser tab backgrounded). Ownership checked; unknown or
/// foreign artifacts read as not found.
pub async fn delete_artifact_preview_token_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
) -> Response {
	tracing::trace!("DELETE /api/v1/artifacts/{artifact_id}/preview-token");

	match core_artifacts::get_artifact(&state.db, claims.sub, artifact_id) {
		Ok(_) => match state.cache.delete(&preview_token_cache_key(artifact_id)) {
			Ok(()) => StatusCode::NO_CONTENT.into_response(),
			Err(e) => map_error(e),
		},
		Err(e) => map_error(e),
	}
}

/// The preview route: serves one artifact file inline with its real content
/// type and `no-store` (cache-busting queries are ignored). The token is the
/// first path segment after `/preview`, so relative assets keep it; empty path
/// serves `index.html`. Ownership and path confinement live in core, and every
/// file failure reads as 404. Authenticated by [`preview_auth`] (the handler
/// reads the injected [`PreviewGrant`]); marked with [`PreviewFrame`] so
/// `security_headers` drops `X-Frame-Options` and sends the preview CSP.
pub async fn get_artifact_preview_handler(
	State(state): State<HttpServerState>,
	Extension(grant): Extension<PreviewGrant>,
	Path((artifact_id, _token, raw_path)): Path<(ArtifactId, String, String)>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts/{artifact_id}/preview");

	serve_preview(&state, grant.user_id, artifact_id, &raw_path)
}

/// The empty-path preview (`/preview/{token}` and `/preview/{token}/` serve
/// `index.html`): the wildcard route only matches one or more path segments.
pub async fn get_artifact_preview_index_handler(
	State(state): State<HttpServerState>,
	Extension(grant): Extension<PreviewGrant>,
	Path((artifact_id, _token)): Path<(ArtifactId, String)>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts/{artifact_id}/preview");

	serve_preview(&state, grant.user_id, artifact_id, "")
}

fn serve_preview(
	state: &HttpServerState,
	user_id: UserId,
	artifact_id: ArtifactId,
	raw_path: &str,
) -> Response {
	// The design system's studio document is generated, not a file on disk:
	// the reserved path is intercepted before the regular file lookup.
	let loaded = if raw_path.trim_start_matches('/') == core_studio::STUDIO_DOCUMENT_PATH {
		core_studio::load_studio_document(&state.db, &state.data_dir, user_id, artifact_id)
	} else {
		core_artifacts::load_preview_file(
			&state.db,
			&state.data_dir,
			user_id,
			artifact_id,
			raw_path,
		)
	};
	let response = match loaded {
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

/// GET /api/v1/artifacts/{id}/thumbnail — the artifact's stored card image,
/// captured on request when missing or stale. Ownership failures map as
/// usual; a missing folder/page, no browser or sandbox, and capture failures
/// all return an empty, uncached 404 so the card keeps its placeholder.
pub async fn get_artifact_thumbnail_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(artifact_id): Path<ArtifactId>,
) -> Response {
	tracing::trace!("GET /api/v1/artifacts/{artifact_id}/thumbnail");

	let db = Arc::clone(&state.db);
	let data_dir = Arc::clone(&state.data_dir);
	let limits = Arc::clone(&state.limits);
	let user_id = claims.sub;
	let loaded = match spawn_blocking(move || {
		core_thumbnails::load_or_capture_thumbnail(&db, &data_dir, &limits, user_id, artifact_id)
	})
	.await
	{
		Ok(result) => result,
		Err(error) => return internal_error("artifact thumbnail task", &error),
	};

	match loaded {
		Ok(Some(thumbnail)) => (
			[(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, THUMBNAIL_CACHE_CONTROL)],
			thumbnail.png,
		)
			.into_response(),
		Ok(None) => (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-store")]).into_response(),
		Err(e) => map_error(e),
	}
}

#[cfg(test)]
#[path = "artifact.test.rs"]
mod tests;
