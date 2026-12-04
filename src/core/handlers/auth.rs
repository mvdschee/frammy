use crate::core::models::store::Whitelist;
use crate::{Error, Result};
use serde::Deserialize;

// --- TODO: memory cache ---
// There is no global DB. Active sessions and rate limiting live in a global
// in-memory cache (similar to Kestrel's Redis cache, without Redis).
// The cache type is TBD, leave it open for the human to decide.
// Signatures below take the cache as a parameter; the concrete type is a TODO.

/// Login: verify credentials, create a session, return the user + tokens.
/// TODO: implement.
pub async fn login(
	// cache: &MemoryCache, // TODO: concrete type TBD
	email: &str,
	password: &str,
) -> Result<SuccessAuthResponse> {
	// TODO: implement — verify credentials (dummy Argon2 hash on every request),
	// create session in the memory cache, return LoginOutcome.
	Err(Error::Unknown)
}

/// Logout: revoke the session server-side (refresh token deleted from cache).
/// TODO: implement.
pub async fn logout(
	// cache: &MemoryCache, // TODO: concrete type TBD
	refresh_token: &str,
) -> Result<()> {
	// TODO: implement — delete refresh token from cache.
	Err(Error::Unknown)
}

/// Refresh: rotate the refresh token on every use (one-time-use).
/// TODO: implement.
pub async fn refresh(
	// cache: &MemoryCache, // TODO: concrete type TBD
	refresh_token: &str,
) -> Result<SuccessAuthResponse> {
	// TODO: implement — validate refresh token, rotate it, return new tokens.
	Err(Error::Unknown)
}

/// Register: create an account for a whitelisted email.
/// Raw request shape for register. Can be incomplete (id comes from path).
#[derive(Debug, Clone, Deserialize)]
pub struct UserPayload {
	pub email: String,
	pub password: String,
	pub name: Option<String>,
}

pub async fn register(
	// cache: &MemoryCache, // TODO: concrete type TBD
	payload: UserPayload,
) -> Result<SuccessAuthResponse> {
	// TODO: implement — check whitelist, create account, mark entry consumed, log in.
	Err(Error::Unknown)
}

/// Forgot password: always returns Ok, never reveals whether the email exists.
/// TODO: implement.
pub async fn forgot_password(
	// cache: &MemoryCache, // TODO: concrete type TBD
	email: &str,
) -> Result<()> {
	// TODO: implement — always Ok, no enumeration.
	Err(Error::Unknown)
}

/// Reset password: validate token, apply mutation.
/// TODO: implement.
pub async fn reset_password(
	// cache: &MemoryCache, // TODO: concrete type TBD
	token: &str,
	new_password: &str,
) -> Result<()> {
	// TODO: implement — validate token, reset password, revoke sessions.
	Err(Error::Unknown)
}

/// Admin: invite a user to the whitelist.
/// TODO: implement.
pub async fn whitelist_invite(
	// whitelist: &Whitelist, // TODO: concrete store TBD
	email: &str,
) -> Result<()> {
	// TODO: implement — add email to whitelist.
	Err(Error::Unknown)
}

/// Admin: list whitelisted emails.
/// TODO: implement.
pub async fn whitelist_list(// whitelist: &Whitelist, // TODO: concrete store TBD
) -> Result<Whitelist> {
	// TODO: implement — return all whitelisted emails.
	Err(Error::Unknown)
}

/// Admin: remove a whitelisted email.
/// TODO: implement.
pub async fn whitelist_remove(
	// whitelist: &Whitelist, // TODO: concrete store TBD
	email: &str,
) -> Result<()> {
	// TODO: implement — remove email from whitelist.
	Err(Error::Unknown)
}

// --- Outcome types ---

/// What login returns: the user + the tokens to set as cookies.
#[derive(Debug, Clone)]
pub struct SuccessAuthResponse {
	pub access_token: String,
	pub refresh_token: String,
}

// --- TODO: session store ---
// The memory cache stores active sessions (refresh token hash → session).
// The concrete cache type and its API are TBD, see TODO above.
// RefreshToken and PasswordResetToken models exist but are not yet wired
// into the cache. The human should decide how the cache is structured.
