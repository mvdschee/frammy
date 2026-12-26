//! Group handlers: the sidebar's chat groups (plain named folders).

use crate::{
	core::{
		handlers::chat::groups as core_groups,
		models::{
			auth::Claims,
			chat::groups::{CreateGroupPayload, GroupId, UpdateGroupPayload},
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

pub async fn create_group_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<CreateGroupPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/groups");

	match core_groups::create_group(&state.db, claims.sub, payload) {
		Ok(group) => (StatusCode::CREATED, Json(group)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn list_groups_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/groups");

	match core_groups::list_groups(&state.db, claims.sub) {
		Ok(list) => Json(list).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn update_group_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(group_id): Path<GroupId>,
	AppJson(payload): AppJson<UpdateGroupPayload>,
) -> Response {
	tracing::trace!("PATCH /api/v1/groups/{group_id}");

	match core_groups::update_group(&state.db, claims.sub, group_id, payload) {
		Ok(group) => Json(group).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn delete_group_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(group_id): Path<GroupId>,
) -> Response {
	tracing::trace!("DELETE /api/v1/groups/{group_id}");

	match core_groups::delete_group(&state.db, claims.sub, group_id) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}
