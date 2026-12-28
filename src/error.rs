//! Errors: the domain error types and the error mapping.

use thiserror::Error as DisplayError;

pub type Result<T> = core::result::Result<T, Error>;

/// Typed provider/search failure categories. Safe metadata only: no upstream
/// body, reqwest diagnostic, internal URL or echoed request text can enter
/// this type. Each variant maps to one stable machine `code` and a generic
/// client message, so REST envelopes and SSE error events never expose raw
/// provider text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderError {
	/// The provider rejected the credentials (401/403).
	Authentication,
	/// The provider throttled the request (429).
	RateLimit,
	/// The provider refused zero-retention traffic, or the provider cannot
	/// enforce zero retention and the request was stopped before any network
	/// call (Runware).
	ZeroRetentionUnsupported,
	/// The provider rejected the request (400/404/422 and similar).
	InvalidRequest,
	/// The provider's response was malformed or violated the wire contract.
	InvalidResponse,
	/// Connection/transport failure before or during a response.
	Transport,
	/// Waiting for headers, a stream read or a whole request timed out.
	Timeout,
	/// A response body, SSE frame or stream exceeded its explicit bound.
	ResponseLimitExceeded,
}

impl ProviderError {
	/// Stable machine code for REST envelopes and SSE error events.
	pub const fn code(self) -> &'static str {
		match self {
			Self::Authentication => "provider_authentication",
			Self::RateLimit => "provider_rate_limit",
			Self::ZeroRetentionUnsupported => "provider_zero_retention",
			Self::InvalidRequest => "provider_invalid_request",
			Self::InvalidResponse => "provider_invalid_response",
			Self::Transport => "provider_transport",
			Self::Timeout => "provider_timeout",
			Self::ResponseLimitExceeded => "provider_response_limit",
		}
	}

	/// Generic client wording. Deliberately carries no upstream text.
	pub const fn client_message(self) -> &'static str {
		match self {
			Self::Authentication => "provider authentication failed",
			Self::RateLimit => "provider rate limit reached",
			Self::ZeroRetentionUnsupported => {
				"provider has no zero-retention endpoint for this request"
			},
			Self::InvalidRequest => "provider rejected the request",
			Self::InvalidResponse => "provider returned an invalid response",
			Self::Transport => "provider could not be reached",
			Self::Timeout => "provider request timed out",
			Self::ResponseLimitExceeded => "provider response exceeded the size limit",
		}
	}
}

impl std::fmt::Display for ProviderError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(self.client_message())
	}
}

impl std::error::Error for ProviderError {}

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

	/// Model provider failure. Safe metadata only: the variant names the
	/// failure class; raw provider bodies, reqwest diagnostics, internal URLs
	/// and text that may echo user content never enter this type. HTTP errors
	/// map to a generic envelope with a stable machine code; the SSE stream
	/// carries the same code and generic message. Never log raw upstream text —
	/// log [`Error::label`] or [`ProviderError::code`] plus metadata instead.
	#[error("provider error: {0}")]
	Provider(#[from] ProviderError),

	/// The resource is busy with another run (e.g. a background pass is
	/// already in flight). Client: generic 409.
	#[error("conflict: {0}")]
	Conflict(String),

	/// A background job's own failure reason. The text is app-owned and
	/// content-free (counts, fixed phrases), so it is safe to log and to show
	/// admins through [`Error::reason`]; never put provider text, file
	/// contents or user input in it. Client: generic 500.
	#[error("background task error: {0}")]
	Task(String),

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
			Self::Task(_) => "task",
			Self::LockPoisoned => "lock poisoned",
		}
	}

	/// Text that is safe to log and show to admins: only variants whose
	/// payload is app-owned and content-free carry one (a provider failure's
	/// machine code, a background job's reason). `None` everywhere else —
	/// use [`label`] there, never the Display text.
	pub fn reason(&self) -> Option<&str> {
		match self {
			Self::Provider(error) => Some(error.code()),
			Self::Task(reason) => Some(reason),
			_ => None,
		}
	}

	/// [`reason`] when the error has one, otherwise [`label`]. The one call
	/// for log lines and the admin run log.
	pub fn reason_or_label(&self) -> &str {
		self.reason().unwrap_or_else(|| self.label())
	}
}
