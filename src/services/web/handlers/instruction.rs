//! Instruction handlers: gather and apply instructions for user preferences.

use crate::{
	core::{handlers::settings::instruction as core_instruction, models::auth::Claims},
	services::web::{HttpServerState, extractors::AppJson, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::State,
	response::{IntoResponse, Response},
};

/// POST /api/v1/user/instruction/gather — asks the model to revise the
/// account's system instruction from its memory files, and returns the
/// proposal as a line diff against the stored instruction.
pub async fn gather_instruction_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("POST /api/v1/user/instruction/gather");

	match core_instruction::gather_instruction(
		&state.db,
		&state.data_dir,
		claims.sub,
		state.local_models_url.clone(),
	)
	.await
	{
		Ok(response) => Json(response).into_response(),
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/user/instruction/apply — stores the composed instruction.
pub async fn apply_instruction_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<core_instruction::ApplyPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/user/instruction/apply");

	match core_instruction::apply_instruction(&state.db, claims.sub, payload) {
		Ok(settings) => Json(settings).into_response(),
		Err(e) => map_error(e),
	}
}
