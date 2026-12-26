//! Errors: the domain error types and the error mapping.

use thiserror::Error as DisplayError;

pub type Result<T> = core::result::Result<T, Error>;

/// Domain errors. The `Display` string of every variant is safe to show to a
/// client; the underlying cause (if any) is only for tracing at the API layer.
/// The API layer maps these to generic responses and logs the full error.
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

	/// Domain-level auth failure with a human-readable, client-safe reason
	/// (e.g. password too short, email malformed). Client: 4xx with the
	/// reason.
	#[error("auth error: {0}")]
	Auth(String),

	/// Low-level JWT failure (encoding/decoding keys, malformed token,
	/// signature, expiry). Cause preserved for tracing; the API layer maps it
	/// to the same generic 401 as [`Error::InvalidToken`].
	#[error("jwt error: {0}")]
	Jwt(#[from] jsonwebtoken::errors::Error),

	/// Chat domain failure with a client-safe reason (invalid role pairing,
	/// empty model/provider). Client: 4xx with the reason.
	#[error("chat error: {0}")]
	Chat(String),

	/// Artifact domain failure with a client-safe reason (invalid kind, title
	/// out of bounds). Client: 4xx with the reason.
	#[error("artifact error: {0}")]
	Artifact(String),

	/// Project domain failure with a client-safe reason (invalid title,
	/// description or instruction out of bounds). Client: 4xx with the reason.
	#[error("project error: {0}")]
	Project(String),

	/// Uploaded-file failure with a client-safe reason (over the size cap,
	/// invalid file name). Client: 4xx with the reason.
	#[error("upload error: {0}")]
	Upload(String),

	/// The next send would exceed the conversation's hard cap: compaction is
	/// required before the turn (docs/compaction.md, Path B). The envelope
	/// carries code `context_hard_cap` so the chat UI can offer the compact
	/// action instead of a generic failure. Client: 400 with the reason.
	#[error("chat context is full: {0}")]
	ContextHardCap(String),

	/// Attachment image preprocessing failure. Client: generic 500 — the
	/// upload flow passes such files through untouched, so this only fires on
	/// unexpected internal conditions.
	#[error("image error: {0}")]
	Image(String),

	/// Requested resource does not exist or belongs to another user. Client:
	/// 404 with the reason.
	#[error("not found: {0}")]
	NotFound(String),

	/// Model provider failure (request build, transport, a rejected request).
	/// The reason carries the provider's own message, which the client sees
	/// so the user can act on it; Client: 502 with the reason.
	#[error("provider error: {0}")]
	Provider(String),

	/// The resource is busy with another run (e.g. a background pass is
	/// already in flight). Client: 409 with the reason.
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
