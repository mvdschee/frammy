use crate::{
	Error, Result,
	core::models::{
		auth::{
			AccessToken, Claims, Email, JwtSecret, Name, Password, PasswordHash,
			PasswordResetToken, RefreshToken, RefreshTokenRecord, ResetToken, Role,
			SuccessAuthResponse, TokenHash, User, UserPayload,
		},
		store::{Store, Whitelist},
	},
};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use chrono::{Duration as ChronoDuration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
	collections::HashMap,
	sync::{Mutex, OnceLock},
	time::{Duration, Instant},
};
use uuid::Uuid;

// --- Constants ---
const ACCESS_TOKEN_TTL_SECS: usize = 15 * 60;
const REFRESH_TOKEN_TTL_DAYS: i64 = 7;
const RESET_TOKEN_TTL_MINS: i64 = 60;

const LOGIN_LIMIT: u32 = 5;
const LOGIN_WINDOW: Duration = Duration::from_secs(60);
const REGISTER_LIMIT: u32 = 5;
const REGISTER_WINDOW: Duration = Duration::from_secs(60);
const FORGOT_LIMIT: u32 = 3;
const FORGOT_WINDOW: Duration = Duration::from_secs(60 * 60);
const REFRESH_LIMIT: u32 = 30;
const REFRESH_WINDOW: Duration = Duration::from_secs(60);

// --- In-memory state ---
//
// Single-binary deployment: rate limiting and short-lived reset tokens live in
// process memory (no Redis).

/// Server-wide fixed-window rate limiter, keyed per endpoint.
#[derive(Default)]
pub struct RateLimiter {
	buckets: Mutex<HashMap<String, (u32, Instant)>>,
}

impl RateLimiter {
	/// Returns `false` when `limit` is exceeded within `window`.
	pub fn check(&self, key: &str, limit: u32, window: Duration) -> Result<bool> {
		let now = Instant::now();
		let mut buckets = self.buckets.lock().map_err(|_| Error::LockPoisoned)?;
		let entry = buckets.entry(key.to_string()).or_insert((0, now + window));

		if now >= entry.1 {
			*entry = (0, now + window);
		}

		entry.0 += 1;

		Ok(entry.0 <= limit)
	}
}

/// In-memory cache for password-reset tokens (1 hour, one-time-use).
#[derive(Default)]
pub struct AuthCache {
	reset_tokens: Mutex<HashMap<String, PasswordResetToken>>,
}

impl AuthCache {
	fn insert_reset_token(&self, user_id: Uuid) -> Result<String> {
		let token = Uuid::new_v4().to_string();
		let reset = PasswordResetToken {
			id: Uuid::new_v4(),
			user_id,
			token_hash: TokenHash::new(token_hash(&token)),
			expires_at: Utc::now() + ChronoDuration::minutes(RESET_TOKEN_TTL_MINS),
			created_at: Utc::now(),
		};
		self.reset_tokens
			.lock()
			.map_err(|_| Error::LockPoisoned)?
			.insert(token_hash(&token), reset);
		Ok(token)
	}

	/// One-time use: the token is consumed whether or not it is still valid.
	fn take_reset_token(&self, token: &str) -> Result<Option<PasswordResetToken>> {
		let mut tokens = self.reset_tokens.lock().map_err(|_| Error::LockPoisoned)?;
		Ok(tokens.remove(&token_hash(token)).filter(|t| t.expires_at > Utc::now()))
	}
}

// --- Helpers ---

// Pre-computed dummy Argon2 hash used to normalise response latency when no
// user record exists (timing oracle for email enumeration, see spec 01-auth).
// The input is a constant, so hashing cannot fail; a failed attempt is not
// cached and the next call recomputes.
static DUMMY_HASH: OnceLock<String> = OnceLock::new();

fn get_dummy_hash() -> Result<String> {
	if let Some(hash) = DUMMY_HASH.get() {
		return Ok(hash.clone());
	}

	let hash = Argon2::default()
		.hash_password(b"frammy-dummy-constant-work")
		.map(|h| h.to_string())
		.map_err(|e| Error::Auth(e.to_string()))?;

	Ok(DUMMY_HASH.get_or_init(|| hash).clone())
}

fn hash_password(password: &Password) -> Result<PasswordHash> {
	Argon2::default()
		.hash_password(password.as_bytes())
		.map(|h| PasswordHash::new(h.to_string()))
		.map_err(|e| Error::Auth(e.to_string()))
}

fn verify_password(password: &Password, hash: &str) -> bool {
	Argon2::default().verify_password(password.as_bytes(), hash).is_ok()
}

fn token_hash(token: &str) -> String {
	hex::encode(Sha256::digest(token.as_bytes()))
}

fn email_hash(email: &Email) -> String {
	token_hash(email.as_str())[..16].to_string()
}

// --- Access tokens (JWT, HS256, 15 min) ---
fn create_access_token(user: &User, jwt_secret: &JwtSecret) -> Result<AccessToken> {
	let now = Utc::now().timestamp() as usize;
	let claims = Claims {
		sub: user.id,
		email: user.email.clone(),
		name: user.name.clone(),
		exp: now + ACCESS_TOKEN_TTL_SECS,
		iat: now,
	};
	let key =
		EncodingKey::from_secret(jwt_secret.as_bytes()).map_err(|e| Error::Auth(e.to_string()))?;

	encode(&Header::default(), &claims, &key)
		.map_err(|e| Error::Auth(e.to_string()))
		.map(AccessToken::new)
}

/// Verifies a JWT access token. HS256 only — any other algorithm is rejected
/// JWT crate errors keep their cause (`Error::Jwt`) for
/// tracing; the API layer maps both to a generic 401.
pub fn verify_access_token(token: &AccessToken, jwt_secret: &JwtSecret) -> Result<Claims> {
	let key = DecodingKey::from_secret(jwt_secret.as_bytes())?;

	Ok(decode::<Claims>(&**token, &key, &Validation::new(Algorithm::HS256))?.claims)
}

// --- Refresh tokens (opaque UUID, SHA-256 hashed in the store, one-time-use) ---

fn create_refresh_token(store: &mut Store, user_id: Uuid) -> Result<RefreshToken> {
	let token = Uuid::new_v4().to_string();

	store.refresh_tokens.push(RefreshTokenRecord {
		id: Uuid::new_v4(),
		user_id,
		token_hash: TokenHash::new(token_hash(&token)),
		expires_at: Utc::now() + ChronoDuration::days(REFRESH_TOKEN_TTL_DAYS),
		created_at: Utc::now(),
	});

	Ok(RefreshToken::new(token))
}

fn revoke_user_sessions(store: &mut Store, user_id: Uuid) {
	store.refresh_tokens.retain(|t| t.user_id != user_id);
}

fn issue_tokens(
	store: &mut Store,
	user: &User,
	jwt_secret: &JwtSecret,
) -> Result<SuccessAuthResponse> {
	let access_token = create_access_token(user, jwt_secret)?;
	let refresh_token = create_refresh_token(store, user.id)?;

	store.save()?;

	Ok(SuccessAuthResponse {
		access_token,
		refresh_token,
	})
}

fn register_account(
	store: &mut Store,
	email: &Email,
	password: &Password,
	name: Option<Name>,
	role: Role,
) -> Result<User> {
	if store.users.iter().any(|u| u.email.eq_ignore_ascii_case(email)) {
		return Err(Error::EmailExists);
	}

	let user = User {
		id: Uuid::new_v4(),
		email: email.clone(),
		name,
		password_hash: hash_password(password)?,
		role,
		created_at: Utc::now(),
	};

	store.users.push(user.clone());

	Ok(user)
}

// --- Handlers ---

/// Login: verify credentials, create a session, return the user + tokens.
/// Audit-logged with the client IP.
pub async fn login(
	store: &mut Store,
	limiter: &RateLimiter,
	jwt_secret: &JwtSecret,
	client_ip: &str,
	email: &Email,
	password: &Password,
) -> Result<SuccessAuthResponse> {
	let key = format!("login:{client_ip}:{}", email_hash(email));
	if !limiter.check(&key, LOGIN_LIMIT, LOGIN_WINDOW)? {
		return Err(Error::RateLimited);
	}

	// Always run Argon2, also for unknown emails, to normalise response
	// latency and prevent user enumeration.
	let stored_hash = store
		.users
		.iter()
		.find(|u| u.email.eq_ignore_ascii_case(email))
		.map(|u| u.password_hash.to_string());
	let password_matches =
		verify_password(password, stored_hash.as_deref().unwrap_or(&get_dummy_hash()?));

	// First run: no account exists — the first login creates the admin
	// account.
	if store.users.is_empty() {
		tracing::info!(client_ip = client_ip, "first login: creating admin account");
		let user = register_account(store, email, password, None, Role::Admin)?;
		return issue_tokens(store, &user, jwt_secret);
	}

	let user = store
		.users
		.iter()
		.find(|u| u.email.eq_ignore_ascii_case(email))
		.filter(|_| password_matches)
		.cloned()
		.ok_or(Error::InvalidCredentials)?;

	tracing::info!(user_id = %user.id, client_ip = client_ip, "login");
	issue_tokens(store, &user, jwt_secret)
}

/// Register: create an account for a whitelisted email, consume the
/// whitelist entry and log the user in.
pub async fn register(
	store: &mut Store,
	limiter: &RateLimiter,
	jwt_secret: &JwtSecret,
	client_ip: &str,
	payload: UserPayload,
) -> Result<SuccessAuthResponse> {
	let key = format!("register:{client_ip}:{}", email_hash(&payload.email));
	if !limiter.check(&key, REGISTER_LIMIT, REGISTER_WINDOW)? {
		return Err(Error::RateLimited);
	}

	// Generic refusal for non-whitelisted emails.
	if !store.whitelist.iter().any(|e| e.eq_ignore_ascii_case(&payload.email)) {
		return Err(Error::InvalidCredentials);
	}

	let user =
		register_account(store, &payload.email, &payload.password, payload.name, Role::User)?;

	// Consume the whitelist entry: the invite is used, the account exists.
	store.whitelist.retain(|e| !e.eq_ignore_ascii_case(&payload.email));
	store.save()?;

	tracing::info!(user_id = %user.id, client_ip = client_ip, "registered");
	issue_tokens(store, &user, jwt_secret)
}

/// Logout: revoke the session server-side (refresh token deleted).
/// Idempotent: an unknown token still returns Ok.
pub async fn logout(store: &mut Store, refresh_token: &RefreshToken) -> Result<()> {
	let hash = token_hash(refresh_token);
	if store.refresh_tokens.iter().any(|t| *t.token_hash == hash) {
		store.refresh_tokens.retain(|t| *t.token_hash != hash);
		store.save()?;
	}
	Ok(())
}

/// Refresh: rotate the refresh token on every use (one-time-use).
pub async fn refresh(
	store: &mut Store,
	limiter: &RateLimiter,
	jwt_secret: &JwtSecret,
	client_ip: &str,
	refresh_token: &RefreshToken,
) -> Result<SuccessAuthResponse> {
	if !limiter.check(&format!("refresh:{client_ip}"), REFRESH_LIMIT, REFRESH_WINDOW)? {
		return Err(Error::RateLimited);
	}

	let hash = token_hash(refresh_token);
	let old = store
		.refresh_tokens
		.iter()
		.find(|t| *t.token_hash == hash && t.expires_at > Utc::now())
		.cloned()
		.ok_or(Error::InvalidToken)?;

	// One-time use: consume the old token before issuing the new pair.
	store.refresh_tokens.retain(|t| t.id != old.id);

	let user =
		store.users.iter().find(|u| u.id == old.user_id).cloned().ok_or(Error::InvalidToken)?;

	issue_tokens(store, &user, jwt_secret)
}

/// Forgot password: always returns Ok, never reveals whether the email exists.
/// v1 has no email delivery (spec open question): the reset token is created
/// in the in-memory cache only. TODO: send the token by email.
pub async fn forgot_password(
	store: &Store,
	cache: &AuthCache,
	limiter: &RateLimiter,
	client_ip: &str,
	email: &Email,
) -> Result<()> {
	let key = format!("forgot:{client_ip}:{}", email_hash(email));
	if !limiter.check(&key, FORGOT_LIMIT, FORGOT_WINDOW)? {
		return Err(Error::RateLimited);
	}

	if let Some(user) = store.users.iter().find(|u| u.email.eq_ignore_ascii_case(email)) {
		let token = cache.insert_reset_token(user.id)?;
		// No email delivery in v1 — logged locally so a self-hosted admin can
		// hand the token to the user. Logs live on the host machine only.
		tracing::info!(
			user_email = %user.email,
			reset_token = %token,
			"password reset token created (no email delivery in v1)"
		);
	}
	Ok(())
}

/// Reset password: validate token, apply mutation, revoke all sessions.
pub async fn reset_password(
	store: &mut Store,
	cache: &AuthCache,
	token: &ResetToken,
	new_password: &Password,
) -> Result<()> {
	// One-time use: consumed whether or not the reset succeeds.
	let reset = cache.take_reset_token(token)?.ok_or(Error::InvalidToken)?;

	let user = store.users.iter_mut().find(|u| u.id == reset.user_id).ok_or(Error::InvalidToken)?;
	user.password_hash = hash_password(new_password)?;
	let user_id = user.id;

	revoke_user_sessions(store, user_id);
	store.save()?;

	tracing::info!(user_id = %user_id, "password reset");
	Ok(())
}

// --- Admin: whitelist management ---

/// Admin: invite a user to the whitelist.
pub async fn whitelist_invite(store: &mut Store, email: &Email) -> Result<()> {
	if store.whitelist.iter().any(|e| e.eq_ignore_ascii_case(email)) {
		return Err(Error::Auth("email already whitelisted".to_string()));
	}

	store.whitelist.push(email.clone());
	store.save()?;

	Ok(())
}

/// Admin: list whitelisted emails.
pub async fn whitelist_list(store: &Store) -> Result<Whitelist> {
	Ok(store.whitelist.clone())
}

/// Admin: remove a whitelisted email.
pub async fn whitelist_remove(store: &mut Store, email: &Email) -> Result<()> {
	store.whitelist.retain(|e| !e.eq_ignore_ascii_case(email));
	store.save()?;
	Ok(())
}
