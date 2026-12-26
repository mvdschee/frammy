//! Errors: the domain error types and the error mapping.

use thiserror::Error as DisplayError;

pub type Result<T> = core::result::Result<T, Error>;

/// Domain errors. `Display` is the internal/diagnostic description; the API
/// layer never sends it in an HTTP error envelope. `map_error` maps every
/// variant to generic client wording plus a stable machine `code` for the few
/// failures the UI branches on (e.g. `context_hard_cap`). Internal failures
/// log their full Display via `internal_error`; content-bearing failures
/// (provider/tool text) log [`Error::label`] plus metadata instead.
#[derive(DisplayError, Debug)]
pub enum Error {
	#[error("environment: `{0}` is not set")]
	Env(String),

	#[error("main loop closed")]
	MainLoopClosed,

	#[error("file system error: {0}")]
	FileSystem(String),

	#[error("IO error: {0}")]
	Io(#[from] std::io::Error),

	#[error("config error: {0}")]
	Config(String),

	#[error("database error: {0}")]
	Database(String),

	#[error("cache error: {0}")]
	Cache(String),

	#[error("unknown error")]
	Unknown,

	/// Wrong email/password combination. Also returned for malformed login
	/// input on purpose (no user enumeration). Client: generic 401.
	#[error("invalid credentials")]
	InvalidCredentials,

	/// Access/refresh/reset token invalid, expired or consumed. The JWT crate
	/// cause is preserved in [`Error::Jwt`] and traced, never shown.
	/// Client: generic 401.
	#[error("invalid or expired token")]
	InvalidToken,

	#[error("email already exists")]
	EmailExists,

	#[error("too many requests, try again later")]
	RateLimited,

	/// Domain-level auth failure with a reason (e.g. password too short, email
	/// malformed). The reason is validation text, not client copy.
	/// Client: generic 400.
	#[error("auth error: {0}")]
	Auth(String),

	/// Low-level JWT failure (encoding/decoding keys, malformed token,
	/// signature, expiry). Cause preserved for tracing; the API layer maps it
	/// to the same generic 401 as [`Error::InvalidToken`].
	#[error("jwt error: {0}")]
	Jwt(#[from] jsonwebtoken::errors::Error),

	/// Chat domain failure with a reason (invalid role pairing, empty
	/// model/provider). Client: generic 400.
	#[error("chat error: {0}")]
	Chat(String),

	/// Artifact domain failure with a reason (invalid kind, title out of
	/// bounds). Client: generic 400.
	#[error("artifact error: {0}")]
	Artifact(String),

	/// Project domain failure with a reason (invalid title, description or
	/// instruction out of bounds). Client: generic 400.
	#[error("project error: {0}")]
	Project(String),

	/// Uploaded-file failure with a reason (over the size cap, invalid file
	/// name). Client: generic 400.
	#[error("upload error: {0}")]
	Upload(String),

	/// The next send would exceed the conversation's hard cap: compaction is
	/// required before the turn (docs/compaction.md, Path B). The envelope
	/// carries code `context_hard_cap` so the chat UI can offer the compact
	/// action instead of a generic failure. Client: generic 400 + code.
	#[error("chat context is full: {0}")]
	ContextHardCap(String),

	/// Attachment image preprocessing failure. Client: generic 500 — the
	/// upload flow passes such files through untouched, so this only fires on
	/// unexpected internal conditions.
	#[error("image error: {0}")]
	Image(String),

	/// Requested resource does not exist or belongs to another user. Client:
	/// generic 404.
	#[error("not found: {0}")]
	NotFound(String),

	/// Model provider failure (request build, transport, a rejected request).
	/// The reason carries the provider's own message. HTTP errors map to a
	/// generic 502; the chat SSE stream forwards the reason in its error event
	/// so the requesting user can act on it. The text can echo request
	/// content: never log it — log [`Error::label`] and metadata instead.
	#[error("provider error: {0}")]
	Provider(String),

	/// The resource is busy with another run (e.g. a background pass is
	/// already in flight). Client: generic 409.
	#[error("conflict: {0}")]
	Conflict(String),

	/// Internal mutex poisoned after a panic elsewhere. Client: generic 500.
	#[error("internal lock poisoned")]
	LockPoisoned,
}

// rusqlite errors map onto Database with `?`; call sites with context use
// Database(format!(...)) directly instead
impl From<rusqlite::Error> for Error {
	fn from(e: rusqlite::Error) -> Self {
		Error::Database(e.to_string())
	}
}

impl Error {
	/// Short static label for log lines that must stay free of user content:
	/// provider responses and filesystem/database errors can echo content or
	/// paths, so log lines name the error kind instead of its text. The API
	/// layer maps the full error to its generic client response.
	pub fn label(&self) -> &'static str {
		match self {
			Self::Env(_) => "env",
			Self::MainLoopClosed => "main loop closed",
			Self::FileSystem(_) => "file system",
			Self::Io(_) => "io",
			Self::Config(_) => "config",
			Self::Database(_) => "database",
			Self::Cache(_) => "cache",
			Self::Unknown => "unknown",
			Self::InvalidCredentials => "invalid credentials",
			Self::InvalidToken => "invalid token",
			Self::EmailExists => "email exists",
			Self::RateLimited => "rate limited",
			Self::Auth(_) => "auth",
			Self::Jwt(_) => "jwt",
			Self::Chat(_) => "chat",
			Self::Artifact(_) => "artifact",
			Self::Project(_) => "project",
			Self::Upload(_) => "upload",
			Self::ContextHardCap(_) => "context hard cap",
			Self::Image(_) => "image",
			Self::NotFound(_) => "not found",
			Self::Provider(_) => "provider",
			Self::Conflict(_) => "conflict",
			Self::LockPoisoned => "lock poisoned",
		}
	}
}
