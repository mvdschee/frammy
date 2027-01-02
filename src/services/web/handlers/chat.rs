//! Chat handlers: conversations, streamed messages, attachments, and status.

use crate::{
	Error,
	core::{
		handlers::{
			artifact::artifacts as artifact_handlers,
			chat::{
				attachments, compaction as core_compaction, conversations as core_chat,
				conversations::ReplyEvent,
				stream_hub::{STREAM_CANCEL_WAIT, StreamRegistry},
			},
			filesystem,
		},
		models::{
			artifact::artifacts::PreviewMediaType,
			auth::{Caller, Claims},
			chat::conversations::{
				AttachmentId, BulkConversationPayload, ConversationId, CreateConversationPayload,
				SendMessagePayload, ServeMediaType, UpdateConversationPayload,
			},
			filesystem::UploadFileName,
		},
	},
	services::{
		providers::ProviderEvent,
		web::{
			HttpServerState,
			extractors::AppJson,
			handlers::upload,
			middleware::{
				PreviewGrant, map_error, preview_response, workspace_preview_token_cache_key,
			},
		},
	},
};
use axum::{
	Extension, Json,
	extract::{DefaultBodyLimit, Multipart, Path, Query, State},
	http::{StatusCode, header},
	response::{
		IntoResponse, Response,
		sse::{Event, KeepAlive, Sse},
	},
};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{Value, json};
use std::{convert::Infallible, sync::Arc};
use tokio::sync::OwnedMutexGuard;

// --- Conversation handlers ---

pub async fn create_conversation_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<CreateConversationPayload>,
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

/// GET /api/v1/conversations/trashed — the account's soft-deleted
/// conversations (the settings' "recently deleted" section).
pub async fn list_trashed_conversations_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/conversations/trashed");

	match core_chat::list_trashed(&state.db, claims.sub) {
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
	AppJson(payload): AppJson<UpdateConversationPayload>,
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

	let _lock = state.streams.lock_conversation(conversation_id).await;
	let result = async {
		core_chat::load_owned_conversation(&state.db, claims.sub, conversation_id)?;
		// Cancel active work under the same coordination purge uses; late
		// persistence writes are already blocked by the deleted_at guard.
		let _ =
			state.streams.cancel_and_wait(conversation_id, claims.sub, STREAM_CANCEL_WAIT).await;
		core_chat::delete_conversation(&state.db, claims.sub, conversation_id)
	}
	.await;
	match result {
		Ok(()) => StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

/// Acquires per-conversation locks in a deterministic order (deduplicated),
/// so concurrent bulk operations cannot deadlock.
async fn lock_conversations(
	streams: &StreamRegistry,
	ids: &[ConversationId],
) -> Vec<OwnedMutexGuard<()>> {
	let mut unique: Vec<ConversationId> = ids.to_vec();
	unique.sort_by_key(|id| id.to_string());
	unique.dedup();
	let mut guards = Vec::with_capacity(unique.len());
	for id in unique {
		guards.push(streams.lock_conversation(id).await);
	}
	guards
}

/// POST /api/v1/conversations/bulk-delete — soft deletes a batch; the ids
/// are the sidebar's multi-select. Not-owned ids are silently not matched.
pub async fn delete_conversations_bulk_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<BulkConversationPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/bulk-delete ({} ids)", payload.ids().len());

	let ids = payload.into_ids();
	let _guards = lock_conversations(&state.streams, &ids).await;
	for id in &ids {
		if core_chat::load_owned_conversation(&state.db, claims.sub, *id).is_ok() {
			let _ = state.streams.cancel_and_wait(*id, claims.sub, STREAM_CANCEL_WAIT).await;
		}
	}
	match core_chat::delete_conversations_bulk(&state.db, claims.sub, &ids) {
		Ok(count) => (StatusCode::OK, Json(json!({ "count": count }))).into_response(),
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/conversations/restore — undoes the soft delete of one id or
/// a batch (the toast's undo action, single and bulk share it).
pub async fn restore_conversations_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	AppJson(payload): AppJson<BulkConversationPayload>,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/restore ({} ids)", payload.ids().len());

	let ids = payload.into_ids();
	let _guards = lock_conversations(&state.streams, &ids).await;
	match core_chat::restore_conversations_bulk(&state.db, claims.sub, &ids) {
		Ok(count) if count == ids.len() => {
			(StatusCode::OK, Json(json!({ "count": count }))).into_response()
		},
		// A mismatch means an id was unknown, another user's, or already
		// purged (a stale undo): the client must not re-insert a ghost row.
		Ok(_) => map_error(Error::NotFound("conversation not found".to_string())),
		Err(e) => map_error(e),
	}
}

// --- Message + streaming handlers ---

/// One [`ReplyEvent`] as JSON for the SSE wire, tagged with its sequence
/// number (the `id:` line) so the client can resume past it.
fn sse_event((seq, event): (u64, Arc<ReplyEvent>)) -> Result<Event, Infallible> {
	let json: Value = match event.as_ref() {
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
			usage,
		}) => {
			json!({
				"type": "done",
				"tool_calls": tool_calls,
				"finish_reason": finish_reason,
				"usage": usage,
			})
		},
		ReplyEvent::Provider(ProviderEvent::Error(error)) => {
			json!({ "type": "error", "code": error.code(), "message": error.client_message() })
		},
		ReplyEvent::ToolDone {
			id,
			name,
		} => {
			json!({ "type": "tool_done", "id": id, "name": name })
		},
		ReplyEvent::Failed(error) => {
			json!({ "type": "error", "code": error.code(), "message": error.message() })
		},
		ReplyEvent::Title(title) => json!({ "type": "title", "title": title }),
		ReplyEvent::Reset => json!({ "type": "reset" }),
	};
	Ok(Event::default()
		.id(seq.to_string())
		.data(serde_json::to_string(&json).unwrap_or_else(|_| "{}".to_string())))
}

fn as_sse(
	stream: impl futures_util::Stream<Item = (u64, Arc<ReplyEvent>)> + Send + 'static,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
	Sse::new(stream.map(sse_event).boxed()).keep_alive(KeepAlive::default())
}

pub async fn send_message_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
	AppJson(payload): AppJson<SendMessagePayload>,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/{conversation_id}/messages");

	match core_chat::send_message(
		core_chat::SendEnv {
			db: Arc::clone(&state.db),
			data_dir: (*state.data_dir).clone(),
			limits: *state.limits,
			local_models_url: state.local_models_url.clone(),
		},
		Caller {
			id: claims.sub,
			email: claims.email,
		},
		conversation_id,
		payload,
		&state.streams,
	)
	.await
	{
		// The run starts at sequence 0 for the sending client: the hub has
		// buffered anything the reply loop emitted meanwhile.
		Ok(hub) => match state.streams.subscribe(conversation_id, &hub, None) {
			Ok(stream) => as_sse(stream).into_response(),
			Err(e) => map_error(e),
		},
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/conversations/{id}/compaction — the chat-UI compaction status:
/// what the next turn would send and whether "compact now" should show.
pub async fn compaction_status_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
) -> Response {
	tracing::trace!("GET /api/v1/conversations/{conversation_id}/compaction");

	match core_compaction::conversation_compaction_status(&state.db, claims.sub, conversation_id) {
		Ok(status) => Json(status).into_response(),
		Err(e) => map_error(e),
	}
}

/// POST /api/v1/conversations/{id}/compact — the manual "compact now" run:
/// skips the background eligibility gates, runs one compaction now.
pub async fn compact_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/{conversation_id}/compact");

	match core_compaction::compact_conversation_now(
		state.db.clone(),
		state.local_models_url.clone(),
		claims.sub,
		conversation_id,
	)
	.await
	{
		Ok(compaction) => Json(compaction).into_response(),
		Err(e) => map_error(e),
	}
}

/// GET /api/v1/compactions — the account's most recent compaction runs, for
/// the settings status list ("has background compaction run?").
pub async fn recent_compactions_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
) -> Response {
	tracing::trace!("GET /api/v1/compactions");

	match core_compaction::recent_compactions(&state.db, claims.sub) {
		Ok(runs) => Json(runs).into_response(),
		Err(e) => map_error(e),
	}
}

#[derive(serde::Deserialize)]
pub struct StreamQuery {
	/// The last sequence number the client saw; events past it are replayed.
	/// Absent: the whole run is replayed (a client with no state, e.g. after
	/// a page refresh).
	pub after: Option<u64>,
}

/// Attaches to the conversation's live reply run, if one exists: replays
/// everything past `after`, then follows live. The run outlives any client
/// disconnect, so this is how a refresh (or another tab) picks the in-flight
/// reply back up. No run reads as not found; the client falls back to the
/// persisted history.
pub async fn stream_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
	Query(query): Query<StreamQuery>,
) -> Response {
	tracing::trace!("GET /api/v1/conversations/{conversation_id}/stream");

	// Ownership and liveness are checked before the registry: unknown and
	// foreign conversations get the same not-found response, and a foreign
	// run is never looked up.
	if let Err(e) = core_chat::load_owned_conversation(&state.db, claims.sub, conversation_id) {
		return map_error(e);
	}
	let Some(hub) = state.streams.get(conversation_id, claims.sub) else {
		return map_error(Error::NotFound("no active stream".to_string()));
	};
	// A client with no state has nothing to gain from a completed run: the
	// persisted history already holds it. Without this, a refresh after the
	// reply finished would replay the whole reply again (runs stay
	// reconnectable for a while). A reconnect *with* a resume point keeps
	// working: it only replays the tail past what the client saw.
	if hub.is_completed() && query.after.is_none() {
		return map_error(Error::NotFound("no active stream".to_string()));
	}
	match state.streams.subscribe(conversation_id, &hub, query.after) {
		Ok(stream) => as_sse(stream).into_response(),
		Err(e) => map_error(e),
	}
}

/// Asks the current run to stop generating; partial output is persisted like
/// a completed round. Waits briefly for the run to wind down, so the client's
/// history refetch right after sees the persisted partial.
pub async fn stop_stream_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/{conversation_id}/stream/stop");

	let _lock = state.streams.lock_conversation(conversation_id).await;
	// Unknown and foreign conversations get the same response and never
	// reach the registry (no timing or existence distinction).
	if let Err(e) = core_chat::load_owned_conversation(&state.db, claims.sub, conversation_id) {
		return map_error(e);
	}
	let Some(hub) = state.streams.get(conversation_id, claims.sub) else {
		// Nothing running: stopping is idempotent.
		return StatusCode::ACCEPTED.into_response();
	};
	hub.cancel();
	let _ = hub.wait_completed(STREAM_CANCEL_WAIT).await;
	StatusCode::ACCEPTED.into_response()
}

// --- Attachment handlers ---

#[derive(Serialize)]
struct UploadedAttachment {
	id: AttachmentId,
	size: u64,
	file_name: Option<UploadFileName>,
	media_type: ServeMediaType,
}

/// Multipart upload of one file. Images are preprocessed (EXIF fix, downscale,
/// JPEG re-encode); other files are stored unchanged. The response carries the
/// one-element list with the id and name the send payload later references.
pub async fn upload_attachment_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
	mut multipart: Multipart,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/{conversation_id}/attachments");

	let field = match upload::single_upload_field(&mut multipart).await {
		Ok(Some(field)) => field,
		Ok(None) => return upload::no_file_response(),
		Err(response) => return response,
	};
	let file_name = match field.file_name {
		Some(raw) => match UploadFileName::try_new(&raw) {
			Ok(name) => Some(name),
			Err(e) => return map_error(e),
		},
		None => None,
	};
	let saved = match attachments::upload_attachment(
		&state.db,
		&state.data_dir,
		&state.limits,
		claims.sub,
		conversation_id,
		file_name,
		field.bytes.into(),
	)
	.await
	{
		Ok(saved) => saved,
		Err(e) => return map_error(e),
	};
	let uploaded = vec![UploadedAttachment {
		id: saved.id,
		size: saved.size.value(),
		file_name: saved.file_name,
		media_type: saved.media_type,
	}];
	Json(uploaded).into_response()
}

/// Serves one stored attachment's bytes; another user's id reads as 404 (no
/// existence leak). Images render inline, other files download with their
/// upload name. Responses are private-cacheable: immutable content keyed by
/// an unguessable id.
pub async fn get_attachment_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(id): Path<AttachmentId>,
) -> Response {
	tracing::trace!("GET /api/v1/attachments/{id}");

	match attachments::load_attachment(&state.db, &state.data_dir, &state.limits, claims.sub, id) {
		Ok(content) => {
			let disposition = if content.media_type.inline_render() {
				"inline"
			} else {
				"attachment"
			};
			let filename = content
				.file_name
				.as_ref()
				.map(|name| filesystem::sanitize_filename(name.as_str()))
				.unwrap_or_else(|| format!("attachment.{}", content.media_type.ext()));
			(
				[
					(header::CONTENT_TYPE, content.media_type.as_str().to_string()),
					(
						header::CONTENT_DISPOSITION,
						format!("{disposition}; filename=\"{filename}\""),
					),
					(header::CACHE_CONTROL, "private, no-store".to_string()),
				],
				content.bytes,
			)
				.into_response()
		},
		Err(e) => map_error(e),
	}
}

/// Serves one workspace file that the `share_file` tool surfaced in the chat.
/// All domain work — ownership, path validation and confinement, the
/// regular-file read and the media-type sniff — lives in
/// `core_chat::load_workspace_file`, which reads every failure as 404. This
/// handler only maps the result onto HTTP: images render inline, everything
/// else downloads — SVG stays an attachment so direct navigation cannot
/// execute it.
pub async fn get_workspace_file_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path((conversation_id, raw_path)): Path<(ConversationId, String)>,
) -> Response {
	tracing::trace!("GET /api/v1/conversations/{conversation_id}/files/{raw_path}");

	match core_chat::load_workspace_file(
		&state.db,
		&state.data_dir,
		&state.limits,
		claims.sub,
		conversation_id,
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
					(header::CACHE_CONTROL, "private, no-store".to_string()),
				],
				file.bytes,
			)
				.into_response()
		},
		Err(e) => map_error(e),
	}
}

#[derive(Serialize)]
struct PreviewTokenResponse {
	token: String,
}

/// Mints the short-lived workspace preview token for the preview URL path,
/// mirroring the artifact preview token: the token rides in the path (not a
/// cookie) because the opaque-origin sandbox makes the iframe's asset
/// requests cross-site.
pub async fn get_workspace_preview_token_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
) -> Response {
	tracing::trace!("POST /api/v1/conversations/{conversation_id}/preview-token");

	match core_chat::mint_workspace_preview_token(
		&state.db,
		claims.sub,
		conversation_id,
		&state.jwt_secret,
	) {
		Ok(minted) => {
			// Only the latest token id is live for this conversation.
			let stored = state.cache.set(
				&workspace_preview_token_cache_key(conversation_id),
				&minted.jti.to_string(),
				artifact_handlers::PREVIEW_TOKEN_TTL_SECS as u64,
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

/// Revokes this conversation's live workspace preview token (the preview is
/// collapsed or the card unmounted). Ownership checked; foreign or unknown
/// conversations read as not found.
pub async fn delete_workspace_preview_token_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(conversation_id): Path<ConversationId>,
) -> Response {
	tracing::trace!("DELETE /api/v1/conversations/{conversation_id}/preview-token");

	match core_chat::load_owned_conversation(&state.db, claims.sub, conversation_id) {
		Ok(_) => match state.cache.delete(&workspace_preview_token_cache_key(conversation_id)) {
			Ok(()) => StatusCode::NO_CONTENT.into_response(),
			Err(e) => map_error(e),
		},
		Err(e) => map_error(e),
	}
}

/// The workspace preview route: serves one shared file inline with its real
/// content type and `no-store` (cache-busting queries are ignored), loaded by
/// `core_chat::load_workspace_file` — ownership, path confinement and the
/// regular-file read all live there, and every file failure reads as 404.
/// The content type is keyed by the file's extension ([`PreviewMediaType`]),
/// like the artifact preview: byte sniffing has no web types and would serve
/// HTML as `text/plain`. Authenticated by [`workspace_preview_auth`] (the
/// handler reads the injected [`PreviewGrant`]); marked with
/// [`preview_response`] so `security_headers` drops `X-Frame-Options` and
/// sends the preview CSP.
pub async fn get_workspace_preview_handler(
	State(state): State<HttpServerState>,
	Extension(grant): Extension<PreviewGrant>,
	Path((conversation_id, _token, raw_path)): Path<(ConversationId, String, String)>,
) -> Response {
	tracing::trace!("GET /api/v1/conversations/{conversation_id}/preview");

	let response = match core_chat::load_workspace_file(
		&state.db,
		&state.data_dir,
		&state.limits,
		grant.user_id,
		conversation_id,
		&raw_path,
	) {
		Ok(file) => (
			[
				(header::CONTENT_TYPE, PreviewMediaType::for_path(&raw_path).as_str().to_string()),
				(header::CACHE_CONTROL, "no-store".to_string()),
			],
			file.bytes,
		)
			.into_response(),
		Err(e) => map_error(e),
	};

	preview_response(response)
}

#[cfg(test)]
#[path = "chat_preview.test.rs"]
mod preview_tests;

#[cfg(test)]
mod tests {
	use super::*;
	use crate::{ProviderError, core::handlers::chat::conversations::ReplyError};
	use futures_util::stream;

	#[tokio::test]
	async fn sse_error_event_carries_only_stable_code_and_generic_message() {
		let events = stream::iter(vec![(
			1u64,
			Arc::new(ReplyEvent::Failed(ReplyError::Provider(ProviderError::Authentication))),
		)]);
		let response = as_sse(events).into_response();
		let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024).await.expect("SSE body");
		let body = String::from_utf8_lossy(&bytes);
		assert!(body.contains("\"type\":\"error\""), "{body}");
		assert!(body.contains("\"code\":\"provider_authentication\""), "{body}");
		assert!(body.contains("\"message\":\"provider authentication failed\""), "{body}");
	}

	#[tokio::test]
	async fn sse_tool_done_event_carries_call_id_and_name() {
		let events = stream::iter(vec![(
			1u64,
			Arc::new(ReplyEvent::ToolDone {
				id: "call_1".to_string(),
				name: "write_file".to_string(),
			}),
		)]);
		let response = as_sse(events).into_response();
		let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024).await.expect("SSE body");
		let body = String::from_utf8_lossy(&bytes);
		assert!(body.contains("\"type\":\"tool_done\""), "{body}");
		assert!(body.contains("\"id\":\"call_1\""), "{body}");
		assert!(body.contains("\"name\":\"write_file\""), "{body}");
	}
}
