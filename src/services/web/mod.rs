//! Web server: the router, the bound listener, and the server state.

use crate::{
	Result,
	core::{
		handlers::chat::stream_hub::StreamRegistry,
		models::{
			auth::{JwtSecret, TokenHash},
			config::{AssetsDir, DataDir, Host, LocalModelsUrl, Port, TrustProxy},
		},
	},
	repository::{cache::CacheRepository, db::Database},
};
use axum::{Router, middleware as axum_middleware};
use std::{net::SocketAddr, sync::Arc};
use tokio::net::TcpListener;

pub mod extractors;
pub mod handlers;
pub mod middleware;
pub mod rate_limit;
pub mod routes;

#[cfg(test)]
#[path = "mod.test.rs"]
mod tests;

/// Concrete dependencies of every route handler. Cloned into the router.
#[derive(Clone)]
pub struct HttpServerState {
	// Arc: both repos are Mutex-wrapped and !Clone; the mutex is the shared
	// state, the Arc lets the state itself be cloned per connection.
	pub db: Arc<Database>,
	pub cache: Arc<CacheRepository>,
	/// Root data directory (config); per-user workspaces live under it.
	pub data_dir: Arc<DataDir>,
	pub jwt_secret: JwtSecret,
	/// SHA-256 hash of the startup setup token; `Some` only while no account
	/// exists. The plaintext is printed once to the server log and never
	/// exposed through an endpoint.
	pub setup_token_hash: Option<TokenHash>,
	/// CORS origins allowed to call the API, from `Config::allowed_origins`.
	pub cors_origins: Arc<Vec<String>>,
	/// Auth cookies get `Secure` when every allowed origin is https (setup.rs
	/// computes it; behind a reverse proxy we can't see TLS from the request).
	pub cookie_secure: bool,
	/// Whether a trusted reverse proxy reports the client IP; see
	/// [`HttpServerState::client_ip`] and [`trusted_client_ip`] in
	/// `middleware.rs` — the proxy must overwrite/append these headers itself
	/// (CF-Connecting-IP, or appending the real client IP to X-Forwarded-For),
	/// so clients cannot rotate fake values past the rate limiter.
	pub trust_proxy: TrustProxy,
	/// Directory with the built SPA; served as the router fallback when it
	/// exists on disk (routes/mod.rs), otherwise the server stays API-only.
	pub assets_dir: AssetsDir,
	/// OpenAI-compatible endpoint of the `local` provider, from
	/// `Config::local_models_url`; `None` disables that provider.
	pub local_models_url: Option<LocalModelsUrl>,
	/// Live reply runs by conversation: the hub a send streams from and a
	/// reconnecting client re-attaches to (handlers/chat.rs).
	pub streams: Arc<StreamRegistry>,
}

/// Where the server binds.
#[derive(Debug, Clone)]
pub struct HttpServerConfig {
	pub host: Host,
	pub port: Port,
}

/// Axum server: owns the built router and the bound listener.
pub struct HttpServer {
	router: Router,
	listener: TcpListener,
}

impl HttpServer {
	pub async fn new(config: HttpServerConfig, state: HttpServerState) -> Result<Self> {
		let cors_origins = state.cors_origins.clone();

		let router = routes::router(&state)
			.layer(axum_middleware::from_fn(middleware::security_headers))
			.layer(middleware::cors_layer(cors_origins))
			.with_state(state);

		let listener =
			TcpListener::bind((config.host.as_str(), *config.port)).await.map_err(|e| {
				crate::Error::Config(format!("cannot bind {}:{}: {e}", config.host, config.port))
			})?;

		Ok(Self {
			router,
			listener,
		})
	}

	/// Serves forever; returns only when the listener stops.
	pub async fn run(self) -> Result<()> {
		axum::serve(self.listener, self.router.into_make_service_with_connect_info::<SocketAddr>())
			.await
			.map_err(|e| crate::Error::Io(std::io::Error::other(e.to_string())))?;

		Ok(())
	}
}
