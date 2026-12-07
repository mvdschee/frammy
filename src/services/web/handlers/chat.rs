use crate::core::handlers::chat::{
	CreateConversationPayload, SendMessagePayload, UpdateConversationPayload,
};
use crate::{
	core::{
		handlers::chat as core_chat,
		models::{auth::Claims, chat::ConversationId},
	},
	services::web::{HttpServerState, middleware::map_error},
};
use axum::{
	Extension, Json,
	extract::{Path, State},
	http::StatusCode,
	response::{
		IntoResponse, Response,
		sse::{Event, KeepAlive, Sse},
	},
};
use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};
use std::convert::Infallible;

// --- Conversation handlers ---

pub async fn create_conversation_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Json(payload): Json<CreateConversationPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/conversations");

	match core_chat::create_conversation(&state.db, claims.sub, payload) {
		Ok(conversation) => (StatusCode::CREATED, Json(conversation)).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn list_conversations_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/conversations");

	match core_chat::list_conversations(&state.db, claims.sub) {
		Ok(list) => Json(list).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn get_messages_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
) -> Response {
	tracing::trace!("GET /api/v1/conversations/{conversation_id}/messages");

	match core_chat::get_messages(&state.db, claims.sub, conversation_id) {
		Ok(messages) => Json(messages).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn update_conversation_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
	Json(payload): Json<UpdateConversationPayload>,
) -> Response {
	tracing::trace!("PATCH /api/v1/conversations/{conversation_id}");

	match core_chat::update_conversation(&state.db, claims.sub, conversation_id, payload) {
		Ok(conversation) => Json(conversation).into_response(),
		Err(e) => map_error(e),
	}
}

pub async fn delete_conversation_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
) -> Response {
	tracing::trace!("DELETE /api/v1/conversations/{conversation_id}");

	match core_chat::delete_conversation(&state.db, claims.sub, conversation_id) {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

// --- Message + streaming handler ---

/// One [`ProviderEvent`] as JSON for the SSE wire.
fn sse_event(event: crate::services::providers::ProviderEvent) -> Result<Event, Infallible> {
	let json: Value = match event {
		crate::services::providers::ProviderEvent::Delta(text) => {
			json!({ "type": "delta", "text": text })
		},
		crate::services::providers::ProviderEvent::ReasoningDelta(text) => {
			json!({ "type": "reasoning", "text": text })
		},
		crate::services::providers::ProviderEvent::ToolDelta(value) => {
			json!({ "type": "tool_delta", "value": value })
		},
		crate::services::providers::ProviderEvent::Done {
			tool_calls,
			finish_reason,
		} => {
			json!({ "type": "done", "tool_calls": tool_calls, "finish_reason": finish_reason })
		},
		crate::services::providers::ProviderEvent::Error(message) => {
			json!({ "type": "error", "message": message })
		},
		crate::services::providers::ProviderEvent::Title(title) => {
			json!({ "type": "title", "title": title })
		},
	};
	Ok(Event::default().data(serde_json::to_string(&json).unwrap_or_else(|_| "{}".to_string())))
}

fn as_sse(
	stream: impl Stream<Item = crate::services::providers::ProviderEvent> + Send + 'static,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
	Sse::new(stream.map(sse_event).boxed()).keep_alive(KeepAlive::default())
}

pub async fn send_message_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
	Json(payload): Json<SendMessagePayload>,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/{conversation_id}/messages");

	match core_chat::send_message(
		state.db.clone(),
		state.cache.clone(),
		(*state.data_dir).clone(),
		claims.sub,
		conversation_id,
		payload,
	)
	.await
	{
		Ok(stream) => as_sse(stream).into_response(),
		Err(e) => map_error(e),
	}
}
