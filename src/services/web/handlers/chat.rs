use crate::{
	core::{
		handlers::chat::{
			CreateConversationPayload, ReplyEvent, SendMessagePayload, UpdateConversationPayload,
		},
		handlers::{attachments, chat as core_chat},
		models::{auth::Claims, chat::AttachmentId, chat::ConversationId},
	},
	services::{
		providers::ProviderEvent,
		web::{HttpServerState, middleware::map_error},
	},
};
use axum::{
	Extension, Json,
	extract::{DefaultBodyLimit, Multipart, Path, State},
	http::{StatusCode, header},
	response::{
		IntoResponse, Response,
		sse::{Event, KeepAlive, Sse},
	},
};
use futures_util::{Stream, StreamExt};
use serde::Serialize;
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

/// One [`ReplyEvent`] as JSON for the SSE wire.
fn sse_event(event: ReplyEvent) -> Result<Event, Infallible> {
	let json: Value = match event {
		ReplyEvent::Provider(ProviderEvent::Delta(text)) => {
			json!({ "type": "delta", "text": text })
		},
		ReplyEvent::Provider(ProviderEvent::ReasoningDelta(text)) => {
			json!({ "type": "reasoning", "text": text })
		},
		ReplyEvent::Provider(ProviderEvent::ToolDelta(call)) => {
			json!({ "type": "tool_delta", "tool_call": call })
		},
		ReplyEvent::Provider(ProviderEvent::Done {
			tool_calls,
			finish_reason,
		}) => {
			json!({ "type": "done", "tool_calls": tool_calls, "finish_reason": finish_reason })
		},
		ReplyEvent::Provider(ProviderEvent::Error(message)) => {
			json!({ "type": "error", "message": message })
		},
		ReplyEvent::Title(title) => json!({ "type": "title", "title": title }),
	};
	Ok(Event::default().data(serde_json::to_string(&json).unwrap_or_else(|_| "{}".to_string())))
}

fn as_sse(
	stream: impl Stream<Item = ReplyEvent> + Send + 'static,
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

// --- Attachment handlers ---

#[derive(Serialize)]
struct UploadedAttachment {
	id: AttachmentId,
	size: u64,
}

/// Multipart upload of one or more images. Each field is preprocessed
/// (EXIF fix, downscale, JPEG re-encode) and stored in the conversation's
/// workspace; the response carries the ids the send payload later references.
pub async fn upload_attachment_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
	mut multipart: Multipart,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/{conversation_id}/attachments");

	let mut uploaded: Vec<UploadedAttachment> = Vec::new();
	while let Some(field) = match multipart.next_field().await {
		Ok(field) => field,
		Err(e) => {
			return (StatusCode::BAD_REQUEST, error_body(&format!("invalid upload: {e}")))
				.into_response();
		},
	} {
		let bytes = match field.bytes().await {
			Ok(bytes) => bytes,
			Err(e) => {
				return (StatusCode::BAD_REQUEST, error_body(&format!("invalid upload: {e}")))
					.into_response();
			},
		};

		match attachments::upload_attachment(
			&state.db,
			&state.data_dir,
			claims.sub,
			conversation_id,
			bytes.into(),
		)
		.await
		{
			Ok(saved) => uploaded.push(UploadedAttachment {
				id: saved.id,
				size: saved.size,
			}),
			Err(e) => return map_error(e),
		}
	}

	if uploaded.is_empty() {
		return (StatusCode::BAD_REQUEST, error_body("no file in upload")).into_response();
	}
	Json(uploaded).into_response()
}

fn error_body(message: &str) -> Json<Value> {
	Json(json!({ "error": message }))
}

/// Serves one stored attachment's bytes; another user's id reads as 404 (no
/// existence leak). Responses are private-cacheable: immutable content keyed
/// by an unguessable id.
pub async fn get_attachment_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(id): Path<AttachmentId>,
) -> Response {
	tracing::trace!("GET /api/v1/attachments/{id}");

	match attachments::load_attachment(&state.db, &state.data_dir, claims.sub, id) {
		Ok(content) => (
			[
				(header::CONTENT_TYPE, content.media_type.as_str().to_string()),
				(header::CACHE_CONTROL, "private, max-age=86400".to_string()),
			],
			content.bytes,
		)
			.into_response(),
		Err(e) => map_error(e),
	}
}
