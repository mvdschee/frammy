pub(crate) use crate::services::web::route_policy::{JSON_BODY_LIMIT, MEMORY_IMPORT_BODY_LIMIT};
use crate::{
	Result,
	core::models::config::StorageLimits,
	services::web::{
		HttpServerState,
		handlers::{
			artifact, auth, chat, group, instance_settings, instruction, memories, project,
			providers, static_assets, system, tasks, usage, user_settings,
		},
		middleware::{
			admin_only, origin_required, preview_protected, protected, workspace_preview_protected,
		},
		rate_limit,
	},
};
use axum::{
	Router,
	extract::DefaultBodyLimit,
	routing::{delete, get, patch, post, put},
};
use std::sync::Arc;

/// Registers routes with the explicit body cap from the single route-policy
/// table. The upload cap comes from the operator's limits, passed down from
/// the setup flow. Every endpoint must have a tier + body-limit entry; a
/// missing entry panics while the router is built (and the route coverage
/// test fails).
macro_rules! routes {
	($limits:expr, $router:expr; $( $method:ident $path:literal => $handler:expr ),+ $(,)?) => {{
		let mut router = $router;
		$(
			router = router.route(
				$path,
				$method($handler).layer(DefaultBodyLimit::max(
					crate::services::web::route_policy::body_limit_for(
						stringify!($method),
						$path,
						&$limits,
					),
				)),
			);
		)+
		router
	}};
}

/// Protected provider routes: per-user API key management (presence only),
/// the instance settings document and the live model list.
pub fn provider_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		get "/providers/keys" => providers::key_status_handler,
		put "/providers/{provider}/key" => providers::set_key_handler,
		delete "/providers/{provider}/key" => providers::delete_key_handler,
		get "/settings" => instance_settings::get_settings_handler,
		get "/providers/{provider}/models" => instance_settings::list_models_handler,
		get "/providers/{provider}/account-usage" => usage::account_usage_handler,
	)
}

/// Protected account routes: the per-user chat settings and memory files,
/// remembered across devices.
pub fn user_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		get "/user/settings" => user_settings::get_user_settings_handler,
		put "/user/settings" => user_settings::update_user_settings_handler,
		get "/user/memories" => memories::list_memories_handler,
		post "/user/memories/import" => memories::import_memories_handler,
		get "/user/memories/export" => memories::export_memories_handler,
		get "/user/memories/trashed" => memories::list_trashed_memories_handler,
		post "/user/memories/restore" => memories::restore_memory_handler,
		get "/user/memories/runs" => memories::memory_runs_handler,
		put "/user/memories/{*path}" => memories::save_memory_handler,
		delete "/user/memories/{*path}" => memories::delete_memory_handler,
		post "/user/instruction/gather" => instruction::gather_instruction_handler,
		post "/user/instruction/apply" => instruction::apply_instruction_handler,
		get "/usage" => usage::get_usage_handler,
	)
}

/// Protected chat routes: conversations and their streamed messages, plus
/// attachment upload and serving.
pub fn chat_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		post "/conversations" => chat::create_conversation_handler,
		get "/conversations" => chat::list_conversations_handler,
		// The trash view (settings "recently deleted" section) and the
		// delete-undo endpoints; single and batch undo share restore.
		get "/conversations/trashed" => chat::list_trashed_conversations_handler,
		post "/conversations/bulk-delete" => chat::delete_conversations_bulk_handler,
		post "/conversations/restore" => chat::restore_conversations_handler,
		patch "/conversations/{id}" => chat::update_conversation_handler,
		delete "/conversations/{id}" => chat::delete_conversation_handler,
		// Sidebar chat groups: plain named folders, no shared state.
		post "/groups" => group::create_group_handler,
		get "/groups" => group::list_groups_handler,
		patch "/groups/{id}" => group::update_group_handler,
		delete "/groups/{id}" => group::delete_group_handler,
		get "/conversations/{id}/messages" => chat::get_messages_handler,
		post "/conversations/{id}/messages" => chat::send_message_handler,
		// Compaction: the chat-UI status (button visibility) and the manual
		// "compact now" run.
		get "/conversations/{id}/compaction" => chat::compaction_status_handler,
		post "/conversations/{id}/compact" => chat::compact_handler,
		// The account's recent compaction runs (the settings status list).
		get "/compactions" => chat::recent_compactions_handler,
		// Workspace files shared into the chat by the `share_file` tool.
		get "/conversations/{id}/files/{*path}" => chat::get_workspace_file_handler,
		// Workspace preview tokens: minted for the HTML/SVG file cards, revoked
		// when the preview closes (same lifecycle as artifact preview tokens).
		post "/conversations/{id}/preview-token" => chat::get_workspace_preview_token_handler,
		delete "/conversations/{id}/preview-token" => chat::delete_workspace_preview_token_handler,
		// Reconnect to a conversation's live reply run (SSE), and stop it.
		get "/conversations/{id}/stream" => chat::stream_handler,
		post "/conversations/{id}/stream/stop" => chat::stop_stream_handler,
		post "/conversations/{id}/attachments" => chat::upload_attachment_handler,
		get "/attachments/{id}" => chat::get_attachment_handler,
	)
}

/// Protected artifact routes: artifact CRUD, artifact↔artifact links and
/// preview-token minting. Creating an artifact provisions its folder;
/// deleting is soft, unlinks linked conversations and (on the later purge)
/// cascades the artifact_links rows. The trash view and the delete-undo
/// restore mirror chats.
pub fn artifact_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		post "/artifacts" => artifact::create_artifact_handler,
		get "/artifacts" => artifact::list_artifacts_handler,
		get "/artifacts/trashed" => artifact::list_trashed_artifacts_handler,
		post "/artifacts/restore" => artifact::restore_artifacts_handler,
		get "/artifacts/{id}" => artifact::get_artifact_handler,
		patch "/artifacts/{id}" => artifact::update_artifact_handler,
		delete "/artifacts/{id}" => artifact::delete_artifact_handler,
		get "/artifacts/{id}/links" => artifact::list_artifact_links_handler,
		get "/artifacts/{id}/thumbnail" => artifact::get_artifact_thumbnail_handler,
		post "/artifacts/{id}/links" => artifact::add_artifact_link_handler,
		delete "/artifacts/{id}/links/{to_id}" => artifact::remove_artifact_link_handler,
		post "/artifacts/{id}/preview-token" => artifact::get_artifact_preview_token_handler,
		delete "/artifacts/{id}/preview-token" => artifact::delete_artifact_preview_token_handler,
	)
}

/// Protected project routes: project CRUD and the files of its shared folder.
/// Creating a project provisions its folder; deleting is hard and unlinks its
/// chats.
pub fn project_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		post "/projects" => project::create_project_handler,
		get "/projects" => project::list_projects_handler,
		get "/projects/{id}" => project::get_project_handler,
		patch "/projects/{id}" => project::update_project_handler,
		delete "/projects/{id}" => project::delete_project_handler,
		get "/projects/{id}/files" => project::list_project_files_handler,
		post "/projects/{id}/files" => project::upload_project_file_handler,
		get "/projects/{id}/files/{*path}" => project::get_project_file_handler,
	)
}

/// Preview routes: authenticated by the short-lived preview token in the URL
/// path, minted via `POST /artifacts/{id}/preview-token` (the sandboxed
/// iframe's asset requests cannot rely on cookies in all browsers). The token
/// segment precedes the file tree so relative assets inherit it; empty path
/// serves index.html.
pub fn preview_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		get "/artifacts/{id}/preview/{token}" => artifact::get_artifact_preview_index_handler,
		get "/artifacts/{id}/preview/{token}/" => artifact::get_artifact_preview_index_handler,
		get "/artifacts/{id}/preview/{token}/{*path}" => artifact::get_artifact_preview_handler,
	)
}

/// Workspace preview routes: the conversation-workspace sibling of
/// [`preview_routes`], authenticated by the token minted via
/// `POST /conversations/{id}/preview-token`. The preview always targets the
/// concrete shared file, so there is no index fallback route.
pub fn workspace_preview_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		get "/conversations/{id}/preview/{token}/{*path}" => chat::get_workspace_preview_handler,
	)
}

/// Public auth routes: register is the only non-admin route that creates an
/// account; the whitelist gate lives inside the core handlers, the rate
/// limits in services/web/route_policy.rs.
pub fn auth_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		post "/auth/register" => auth::register_handler,
		post "/auth/login" => auth::login_handler,
		post "/auth/refresh" => auth::refresh_handler,
		post "/auth/logout" => auth::logout_handler,
		post "/auth/forgot-password" => auth::forgot_password_handler,
		post "/auth/reset-password" => auth::reset_password_handler,
		get "/auth/state" => auth::state_handler,
	)
}

/// Authenticated account routes; rate limits live in
/// services/web/route_policy.rs.
pub fn protected_auth_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		get "/auth/me" => auth::me_handler,
		patch "/auth/me" => auth::update_me_handler,
	)
}

/// Admin routes: the whitelist gate that register checks against, the
/// instance provider configuration and per-model verification of allowed
/// providers.
pub fn admin_routes(limits: &StorageLimits) -> Router<HttpServerState> {
	routes!(
		limits,
		Router::new();
		put "/settings" => instance_settings::update_settings_handler,
		post "/admin/whitelist" => auth::whitelist_invite_handler,
		get "/admin/whitelist" => auth::whitelist_list_handler,
		delete "/admin/whitelist" => auth::whitelist_remove_handler,
		post "/admin/providers/{provider}/verify" => instance_settings::verify_models_handler,
		get "/admin/providers/{provider}/verify" => instance_settings::list_verifications_handler,
		post "/admin/providers/{provider}/models/refresh" => {
			instance_settings::refresh_models_handler
		},
		get "/admin/pricing" => usage::list_pricing_handler,
		put "/admin/pricing" => usage::set_pricing_handler,
		delete "/admin/pricing/{provider}/{*model}" => usage::delete_pricing_handler,
		post "/admin/tasks/{name}/run" => tasks::run_task_handler,
		get "/admin/tasks/runs" => tasks::admin_task_runs_handler,
	)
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
		.route(
			"/healthcheck",
			get(system::healthcheck_handler).layer(DefaultBodyLimit::max(JSON_BODY_LIMIT)),
		)
		.nest("/api/v1", guarded(rate_limit::enforced(auth_routes(&state.limits), state)))
		.nest("/api/v1", guarded(protected(protected_auth_routes(&state.limits), state)))
		.nest("/api/v1", guarded(protected(provider_routes(&state.limits), state)))
		.nest("/api/v1", guarded(protected(user_routes(&state.limits), state)))
		.nest("/api/v1", guarded(protected(chat_routes(&state.limits), state)))
		.nest("/api/v1", guarded(protected(artifact_routes(&state.limits), state)))
		.nest("/api/v1", guarded(protected(project_routes(&state.limits), state)))
		.nest("/api/v1", guarded(preview_protected(preview_routes(&state.limits), state)))
		.nest(
			"/api/v1",
			guarded(workspace_preview_protected(workspace_preview_routes(&state.limits), state)),
		)
		.nest("/api/v1", guarded(admin_only(admin_routes(&state.limits), state)))
		// last, so it only catches paths no route above matched
		.nest("/api/v1", guarded(Router::new().fallback(system::not_found_handler)));

	// Confined whole-server fallback for the built SPA: the asset root is
	// opened once here and served through its handle. Disjoint from the data
	// root (checked above); a missing asset directory leaves the server API-only.
	if let Some(site) = static_assets::open(&state.data_dir, &state.assets_dir)? {
		let site = Arc::new(site);
		let fallback_state = state.clone();

		router = router.fallback(move |req: axum::extract::Request| {
			let site = Arc::clone(&site);
			let state = fallback_state.clone();
			async move { static_assets::serve_limited(&state, &site, req).await }
		});
	}

	Ok(router)
}
