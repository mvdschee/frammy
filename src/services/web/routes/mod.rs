use crate::services::web::{
	HttpServerState,
	handlers::{auth, system},
	middleware::admin_only,
};
use axum::{
	Router,
	routing::{delete, get, post},
};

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
}

/// Admin routes: the whitelist gate that register checks against.
pub fn admin_routes() -> Router<HttpServerState> {
	Router::new()
		.route("/admin/whitelist", post(auth::whitelist_invite_handler))
		.route("/admin/whitelist", get(auth::whitelist_list_handler))
		.route("/admin/whitelist", delete(auth::whitelist_remove_handler))
}

/// Whole server: `/healthcheck` unversioned, everything else under `/api/v1`.
pub fn router(state: &HttpServerState) -> Router<HttpServerState> {
	Router::new()
		.route("/healthcheck", get(system::healthcheck_handler))
		.nest("/api/v1", auth_routes())
		.nest("/api/v1", admin_only(admin_routes(), state))
}
