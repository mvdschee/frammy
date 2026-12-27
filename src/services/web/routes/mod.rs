use crate::{
	Result,
	core::handlers::filesystem,
	services::web::{
		HttpServerState,
		handlers::{
			artifact, auth, chat, group, instance_settings, instruction, memories, project,
			providers, static_assets, system, usage, user_settings,
		},
		middleware::{admin_only, origin_required, preview_protected, protected},
		rate_limit,
	},
};
use axum::{
	Router,
	extract::DefaultBodyLimit,
	http::{Method, Uri},
	routing::{delete, get, patch, post, put},
};
use std::sync::Arc;

/// Protected provider routes: per-user API key management (presence only),
/// the instance settings document and the live model list.
pub fn provider_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/providers/keys", get(providers::key_status_handler))
		.route("/providers/{provider}/key", put(providers::set_key_handler))
		.route("/providers/{provider}/key", delete(providers::delete_key_handler))
		.route("/settings", get(instance_settings::get_settings_handler))
		.route("/providers/{provider}/models", get(instance_settings::list_models_handler))
		.route("/providers/{provider}/account-usage", get(usage::account_usage_handler))
}

/// Protected account routes: the per-user chat settings and memory files,
/// remembered across devices.
pub fn user_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/user/settings", get(user_settings::get_user_settings_handler))
		.route("/user/settings", put(user_settings::update_user_settings_handler))
		.route("/user/memories", get(memories::list_memories_handler))
		.route("/user/memories/import", post(memories::import_memories_handler))
		.route("/user/memories/export", get(memories::export_memories_handler))
		.route("/user/memories/trashed", get(memories::list_trashed_memories_handler))
		.route("/user/memories/restore", post(memories::restore_memory_handler))
		.route("/user/memories/runs", get(memories::memory_runs_handler))
		.route("/user/memories/{*path}", put(memories::save_memory_handler))
		.route("/user/memories/{*path}", delete(memories::delete_memory_handler))
		.route("/user/instruction/gather", post(instruction::gather_instruction_handler))
		.route("/user/instruction/apply", post(instruction::apply_instruction_handler))
		.route("/usage", get(usage::get_usage_handler))
}

/// Protected chat routes: conversations and their streamed messages, plus
/// attachment upload and serving.
pub fn chat_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/conversations", post(chat::create_conversation_handler))
		.route("/conversations", get(chat::list_conversations_handler))
		// The trash view (settings "recently deleted" section) and the
		// delete-undo endpoints; single and batch undo share restore.
		.route("/conversations/trashed", get(chat::list_trashed_conversations_handler))
		.route("/conversations/bulk-delete", post(chat::delete_conversations_bulk_handler))
		.route("/conversations/restore", post(chat::restore_conversations_handler))
		.route("/conversations/{id}", patch(chat::update_conversation_handler))
		.route("/conversations/{id}", delete(chat::delete_conversation_handler))
		// Sidebar chat groups: plain named folders, no shared state.
		.route("/groups", post(group::create_group_handler))
		.route("/groups", get(group::list_groups_handler))
		.route("/groups/{id}", patch(group::update_group_handler))
		.route("/groups/{id}", delete(group::delete_group_handler))
		.route("/conversations/{id}/messages", get(chat::get_messages_handler))
		.route("/conversations/{id}/messages", post(chat::send_message_handler))
		// Compaction: the chat-UI status (button visibility) and the manual
		// "compact now" run.
		.route("/conversations/{id}/compaction", get(chat::compaction_status_handler))
		.route("/conversations/{id}/compact", post(chat::compact_handler))
		// The account's recent compaction runs (the settings status list).
		.route("/compactions", get(chat::recent_compactions_handler))
		// Workspace files shared into the chat by the `share_file` tool.
		.route("/conversations/{id}/files/{*path}", get(chat::get_workspace_file_handler))
		// Reconnect to a conversation's live reply run (SSE), and stop it.
		.route("/conversations/{id}/stream", get(chat::stream_handler))
		.route("/conversations/{id}/stream/stop", post(chat::stop_stream_handler))
		.route(
			"/conversations/{id}/attachments",
			post(chat::upload_attachment_handler)
				.layer(DefaultBodyLimit::max(filesystem::UPLOAD_BODY_LIMIT)),
		)
		.route("/attachments/{id}", get(chat::get_attachment_handler))
}

/// Protected artifact routes: artifact CRUD and preview-token minting. Creating
/// an artifact provisions its folder; deleting is soft and unlinks linked
/// conversations.
pub fn artifact_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/artifacts", post(artifact::create_artifact_handler))
		.route("/artifacts", get(artifact::list_artifacts_handler))
		.route("/artifacts/{id}", get(artifact::get_artifact_handler))
		.route("/artifacts/{id}", patch(artifact::update_artifact_handler))
		.route("/artifacts/{id}", delete(artifact::delete_artifact_handler))
		.route("/artifacts/{id}/preview-token", post(artifact::get_artifact_preview_token_handler))
		.route(
			"/artifacts/{id}/preview-token",
			delete(artifact::delete_artifact_preview_token_handler),
		)
}

/// Protected project routes: project CRUD and the files of its shared folder.
/// Creating a project provisions its folder; deleting is hard and unlinks its
/// chats.
pub fn project_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/projects", post(project::create_project_handler))
		.route("/projects", get(project::list_projects_handler))
		.route("/projects/{id}", get(project::get_project_handler))
		.route("/projects/{id}", patch(project::update_project_handler))
		.route("/projects/{id}", delete(project::delete_project_handler))
		.route("/projects/{id}/files", get(project::list_project_files_handler))
		.route(
			"/projects/{id}/files",
			post(project::upload_project_file_handler)
				.layer(DefaultBodyLimit::max(filesystem::UPLOAD_BODY_LIMIT)),
		)
		.route("/projects/{id}/files/{*path}", get(project::get_project_file_handler))
}

/// Preview routes: authenticated by the short-lived preview token in the URL
/// path, minted via `POST /artifacts/{id}/preview-token` (the sandboxed
/// iframe's asset requests cannot rely on cookies in all browsers). The token
/// segment precedes the file tree so relative assets inherit it; empty path
/// serves index.html.
pub fn preview_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/artifacts/{id}/preview/{token}", get(artifact::get_artifact_preview_index_handler))
		.route(
			"/artifacts/{id}/preview/{token}/",
			get(artifact::get_artifact_preview_index_handler),
		)
		.route(
			"/artifacts/{id}/preview/{token}/{*path}",
			get(artifact::get_artifact_preview_handler),
		)
}

/// Public auth routes: register is the only non-admin route that creates an
/// account; the whitelist gate lives inside the core handlers, the rate
/// limits in services/web/rate_limit.rs.
pub fn auth_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/auth/register", post(auth::register_handler))
		.route("/auth/login", post(auth::login_handler))
		.route("/auth/refresh", post(auth::refresh_handler))
		.route("/auth/logout", post(auth::logout_handler))
		.route("/auth/forgot-password", post(auth::forgot_password_handler))
		.route("/auth/reset-password", post(auth::reset_password_handler))
		.route("/auth/state", get(auth::state_handler))
}

/// Authenticated account routes; rate limits live in
/// services/web/rate_limit.rs.
pub fn protected_auth_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/auth/me", get(auth::me_handler))
		.route("/auth/me", patch(auth::update_me_handler))
}

/// Admin routes: the whitelist gate that register checks against, the
/// instance provider configuration and per-model verification of allowed
/// providers.
pub fn admin_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/settings", put(instance_settings::update_settings_handler))
		.route("/admin/whitelist", post(auth::whitelist_invite_handler))
		.route("/admin/whitelist", get(auth::whitelist_list_handler))
		.route("/admin/whitelist", delete(auth::whitelist_remove_handler))
		.route("/admin/providers/{provider}/verify", post(instance_settings::verify_models_handler))
		.route(
			"/admin/providers/{provider}/verify",
			get(instance_settings::list_verifications_handler),
		)
		.route("/admin/pricing", get(usage::list_pricing_handler))
		.route("/admin/pricing", put(usage::set_pricing_handler))
		.route("/admin/pricing/{provider}/{*model}", delete(usage::delete_pricing_handler))
		.route("/admin/memories/run", post(memories::run_memories_handler))
		.route("/admin/memories/runs", get(memories::admin_memory_runs_handler))
}

/// Whole server: `/healthcheck` unversioned, everything else under `/api/v1`
/// (unknown API paths get a JSON 404), and — when the built SPA exists on
/// disk — every other path serves the SPA with unknown paths falling back to
/// `index.html` (client-side routing).
pub fn router(state: &HttpServerState) -> Result<Router<HttpServerState>> {
	let guarded = |router: Router<HttpServerState>| {
		origin_required(rate_limit::outer_enforced(router, state), state)
	};

	let mut router = Router::new()
		.route("/healthcheck", get(system::healthcheck_handler))
		.nest("/api/v1", guarded(rate_limit::enforced(auth_routes(), state)))
		.nest("/api/v1", guarded(protected(protected_auth_routes(), state)))
		.nest("/api/v1", guarded(protected(provider_routes(), state)))
		.nest("/api/v1", guarded(protected(user_routes(), state)))
		.nest("/api/v1", guarded(protected(chat_routes(), state)))
		.nest("/api/v1", guarded(protected(artifact_routes(), state)))
		.nest("/api/v1", guarded(protected(project_routes(), state)))
		.nest("/api/v1", guarded(preview_protected(preview_routes(), state)))
		.nest("/api/v1", guarded(admin_only(admin_routes(), state)))
		// last, so it only catches paths no route above matched
		.nest("/api/v1", guarded(Router::new().fallback(system::not_found_handler)));

	// Confined whole-server fallback for the built SPA: the asset root is
	// opened once here and served through its handle. Disjoint from the data
	// root (checked above); a missing asset directory leaves the server API-only.
	if let Some(site) = static_assets::open(&state.data_dir, &state.assets_dir)? {
		let site = Arc::new(site);
		router = router.fallback(move |method: Method, uri: Uri| {
			let site = Arc::clone(&site);
			async move { static_assets::serve(&site, method, uri).await }
		});
	}

	Ok(router)
}
