use crate::services::web::{
	HttpServerState,
	handlers::{auth, chat, provider_settings, providers, system, user_settings},
	middleware::{admin_only, protected},
	rate_limit,
};
use axum::{
	Router,
	routing::{delete, get, patch, post, put},
};
use tower_http::services::{ServeDir, ServeFile};

/// Protected provider routes: per-user API key management (presence only),
/// the settings document and the per-user provider configuration.
pub fn provider_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/providers/keys", get(providers::key_status_handler))
		.route("/providers/{provider}/key", put(providers::set_key_handler))
		.route("/providers/{provider}/key", delete(providers::delete_key_handler))
		.route("/settings", get(provider_settings::get_settings_handler))
		.route("/providers/{provider}/models", get(provider_settings::list_models_handler))
}

/// Protected account routes: the per-user chat settings, remembered across
/// devices.
pub fn user_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/user/settings", get(user_settings::get_user_settings_handler))
		.route("/user/settings", put(user_settings::update_user_settings_handler))
}

/// Protected chat routes: conversations and their streamed messages.
pub fn chat_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/conversations", post(chat::create_conversation_handler))
		.route("/conversations", get(chat::list_conversations_handler))
		.route("/conversations/{id}", patch(chat::update_conversation_handler))
		.route("/conversations/{id}", delete(chat::delete_conversation_handler))
		.route("/conversations/{id}/messages", get(chat::get_messages_handler))
		.route("/conversations/{id}/messages", post(chat::send_message_handler))
}

/// Public auth routes: register is the only non-admin route that creates an
/// account; rate limits live inside the core handlers.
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

/// Protected auth routes; rate limits live inside the core handlers.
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
		.route("/settings", put(provider_settings::update_settings_handler))
		.route("/admin/whitelist", post(auth::whitelist_invite_handler))
		.route("/admin/whitelist", get(auth::whitelist_list_handler))
		.route("/admin/whitelist", delete(auth::whitelist_remove_handler))
		.route("/admin/providers/{provider}/verify", post(provider_settings::verify_models_handler))
		.route(
			"/admin/providers/{provider}/verify",
			get(provider_settings::list_verifications_handler),
		)
}

/// Whole server: `/healthcheck` unversioned, everything else under `/api/v1`,
/// and — when the built SPA exists on disk — every other path serves the SPA
/// with unknown paths falling back to `index.html` (client-side routing).
pub fn router(state: &HttpServerState) -> Router<HttpServerState> {
	let mut router = Router::new()
		.route("/healthcheck", get(system::healthcheck_handler))
		.nest("/api/v1", rate_limit::enforced(auth_routes(), state))
		.nest("/api/v1", protected(protected_auth_routes(), state))
		.nest("/api/v1", protected(provider_routes(), state))
		.nest("/api/v1", protected(user_routes(), state))
		.nest("/api/v1", protected(chat_routes(), state))
		.nest("/api/v1", admin_only(admin_routes(), state));

	// foxguard: ignore[rs/no-path-traversal]
	// assets dir comes from `safe_path`-validated config, never user input
	let path = std::path::Path::new(state.assets_dir.as_str());

	if path.is_dir() {
		router = router.fallback_service(
			ServeDir::new(state.assets_dir.as_str())
				.fallback(ServeFile::new(path.join("index.html"))),
		);
	}

	router
}
