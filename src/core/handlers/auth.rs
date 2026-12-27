use crate::{
	Error, Result,
	core::models::auth::{
		AccessToken, Claims, ClientIp, Email, InviteToken, JwtId, JwtSecret, LoginPayload, Name,
		Password, PasswordHash, RefreshToken, RefreshTokenId, RefreshTokenRecord, ResetToken, Role,
		SetupToken, SuccessAuthResponse, TokenHash, UnixSeconds, User, UserId, UserPayload,
		Whitelist,
	},
	repository::{
		cache::CacheRepository,
		db::{Database, DbValue},
		schemas,
	},
};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use chrono::{Duration as ChronoDuration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use uuid::Uuid;

// --- Constants ---
// Public: the web layer gives its auth cookies the same lifetime as the
// tokens they carry.
pub const ACCESS_TOKEN_TTL_SECS: usize = 15 * 60;
pub const REFRESH_TOKEN_TTL_DAYS: i64 = 7;
const RESET_TOKEN_TTL_SECS: u64 = 60 * 60;

// --- In-memory state ---
//
// Single-binary deployment: short-lived reset tokens live in the
// CacheRepository (process memory, no Redis). See repository/cache.rs:
// `set`/`get` + `delete` are the one-time-use token store. Rate limiting is
// web-layer policy (services/web/rate_limit.rs), not domain logic.

// --- Reset tokens in the cache ---
//
// Key: `reset:<sha256(token)>`, value: the user id, TTL = token lifetime.
// The stored user id is the only field read downstream; the token itself is
// never stored, only its hash.

fn insert_reset_token(cache: &CacheRepository, user_id: UserId) -> Result<ResetToken> {
	let token = ResetToken::new(Uuid::new_v4().to_string());
	cache.set(
		&reset_token_key(&token_hash(token.expose())),
		&user_id.to_string(),
		RESET_TOKEN_TTL_SECS,
	)?;
	Ok(token)
}

/// One-time use: the token is consumed whether or not it is still valid.
fn take_reset_token(cache: &CacheRepository, token: &ResetToken) -> Result<Option<UserId>> {
	let taken = cache.take(&reset_token_key(&token_hash(token.expose())))?;
	Ok(taken.as_deref().and_then(|v| UserId::parse(v).ok()))
}

// --- Helpers ---

// Pre-computed dummy Argon2 hash used to normalise response latency when no
// user record exists (timing oracle for email enumeration, see spec 01-auth).
// The input is a constant, so hashing cannot fail; a failed attempt is not
// cached and the next call recomputes.
static DUMMY_HASH: OnceLock<PasswordHash> = OnceLock::new();

fn get_dummy_hash() -> Result<PasswordHash> {
	if let Some(hash) = DUMMY_HASH.get() {
		return Ok(hash.clone());
	}

	let hash = Argon2::default()
		.hash_password(b"frammy-dummy-constant-work")
		.map(|h| PasswordHash::new(h.to_string()))
		.map_err(|e| Error::Auth(e.to_string()))?;

	Ok(DUMMY_HASH.get_or_init(|| hash).clone())
}

fn hash_password(password: &Password) -> Result<PasswordHash> {
	Argon2::default()
		.hash_password(password.as_bytes())
		.map(|h| PasswordHash::new(h.to_string()))
		.map_err(|e| Error::Auth(e.to_string()))
}

fn verify_password(password: &Password, hash: &PasswordHash) -> bool {
	Argon2::default().verify_password(password.as_bytes(), hash.expose()).is_ok()
}

fn token_hash(token: &str) -> TokenHash {
	TokenHash::new(hex::encode(Sha256::digest(token.as_bytes())))
}

fn hashes_equal(a: &TokenHash, b: &TokenHash) -> bool {
	let a = a.expose().as_bytes();
	let b = b.expose().as_bytes();
	if a.len() != b.len() {
		return false;
	}
	let mut diff = 0u8;
	for (left, right) in a.iter().zip(b.iter()) {
		diff |= left ^ right;
	}
	diff == 0
}

fn generate_hashed_token() -> Result<(String, TokenHash)> {
	let mut bytes = [0u8; 32];

	getrandom::fill(&mut bytes).map_err(|_| Error::Auth("token generation failed".to_string()))?;

	let token = hex::encode(bytes);
	let hash = token_hash(&token);

	Ok((token, hash))
}

/// Generates a fresh 256-bit setup token for first-admin creation. The caller
/// keeps only the returned SHA-256 hash in process state and prints the
/// plaintext once at info level.
pub fn generate_setup_token() -> Result<(SetupToken, TokenHash)> {
	let (token, hash) = generate_hashed_token()?;
	Ok((SetupToken::new(token), hash))
}

/// Generates a fresh 256-bit invite token. The whitelist row keeps only the
/// returned hash; the plaintext is shown once to the admin.
fn generate_invite_token() -> Result<(InviteToken, TokenHash)> {
	let (token, hash) = generate_hashed_token()?;
	Ok((InviteToken::new(token), hash))
}

// Cache key: the hash of the token, so the raw token never appears in a key.
fn reset_token_key(token_hash: &TokenHash) -> String {
	format!("reset:{}", token_hash.expose())
}

// --- Store parameters ---
//
// Email/Name wrap validated values; their Display strings are the stored TEXT.

fn name_param(name: Option<&Name>) -> DbValue {
	match name {
		Some(n) => DbValue::Text(n.to_string()),
		None => DbValue::Null,
	}
}

fn email_param(email: &Email) -> DbValue {
	DbValue::Text(email.to_string())
}

/// Reads a whitelist row's stored invite hash inside an open transaction.
/// `None` means no row or a legacy `NULL` invite; both cannot register.
fn find_invite_hash(tx: &Connection, email: &Email) -> Result<Option<TokenHash>> {
	let stored = tx
		.query_row(
			schemas::WHITELIST_FIND_TOKEN_BY_EMAIL,
			params_from_iter(vec![email_param(email)]),
			|row| row.get::<_, Option<String>>(0),
		)
		.optional()?
		.flatten();

	Ok(stored.map(TokenHash::new))
}

// --- Access tokens (JWT, HS256, 15 min) ---
fn create_access_token(user: &User, jwt_secret: &JwtSecret) -> Result<AccessToken> {
	let now = Utc::now().timestamp() as usize;
	let claims = Claims {
		sub: user.id,
		email: user.email.clone(),
		name: user.name.clone(),
		exp: UnixSeconds::new(now + ACCESS_TOKEN_TTL_SECS),
		iat: UnixSeconds::new(now),
		jti: JwtId::new(),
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

// --- Authenticated user identity / first-run state ---

/// `GET /auth/me` core: fetch the user for a verified token subject. Errors
/// with [`Error::InvalidToken`] when the account no longer exists.
pub async fn me(db: &Database, user_id: UserId) -> Result<User> {
	db.get_record::<User>(schemas::USERS_FIND_BY_ID, vec![DbValue::Text(user_id.to_string())])?
		.ok_or(Error::InvalidToken)
}

/// `GET /auth/state` core: first-run probe — true while no account exists.
pub async fn first_run(db: &Database) -> Result<bool> {
	Ok(db.count(schemas::USERS_COUNT, &[])? == 0)
}

// --- Refresh tokens (opaque UUID, SHA-256 hashed in the store, one-time-use) ---

fn create_refresh_token(db: &Database, user_id: UserId) -> Result<RefreshToken> {
	let token = Uuid::new_v4().to_string();
	let record = RefreshTokenRecord {
		id: RefreshTokenId::new(),
		user_id,
		token_hash: token_hash(&token),
		expires_at: Utc::now() + ChronoDuration::days(REFRESH_TOKEN_TTL_DAYS),
		created_at: Utc::now(),
	};

	db.execute(
		schemas::REFRESH_TOKENS_INSERT,
		vec![
			DbValue::Text(record.id.to_string()),
			DbValue::Text(record.user_id.to_string()),
			DbValue::Text(record.token_hash.expose().to_string()),
			DbValue::Text(record.expires_at.to_rfc3339()),
			DbValue::Text(record.created_at.to_rfc3339()),
		],
	)?;

	Ok(RefreshToken::new(token))
}

fn revoke_user_sessions(db: &Database, user_id: UserId) -> Result<()> {
	db.execute(schemas::REFRESH_TOKENS_DELETE_BY_USER, vec![DbValue::Text(user_id.to_string())])?;
	Ok(())
}

fn issue_tokens(db: &Database, user: &User, jwt_secret: &JwtSecret) -> Result<SuccessAuthResponse> {
	let access_token = create_access_token(user, jwt_secret)?;
	let refresh_token = create_refresh_token(db, user.id)?;

	Ok(SuccessAuthResponse {
		access_token,
		refresh_token,
	})
}

// --- Handlers ---

/// Login: verify credentials, create a session, return the user + tokens.
/// Audit-logged with the client IP. While no account exists, creating the
/// first admin additionally requires the startup setup token.
pub async fn login(
	db: &Database,
	jwt_secret: &JwtSecret,
	client_ip: &ClientIp,
	payload: LoginPayload,
	expected_setup_hash: Option<&TokenHash>,
) -> Result<SuccessAuthResponse> {
	let LoginPayload {
		email,
		password,
		setup_token,
		name,
	} = payload;

	if db.count(schemas::USERS_COUNT, &[])? == 0 {
		// First-run login: the setup token gates admin creation. The
		// conditional insert is the second invariant: two concurrent first
		// logins cannot both become admin, and the loser reloads the winner.
		let token_matches = match (setup_token.as_ref(), expected_setup_hash) {
			(Some(token), Some(expected)) => hashes_equal(&token_hash(token.expose()), expected),
			_ => false,
		};
		if !token_matches {
			// Keep the response-latency shape of a normal login attempt.
			let _ = verify_password(&password, &get_dummy_hash()?);
			return Err(Error::InvalidToken);
		}

		let user = User {
			id: UserId::new(),
			email: email.clone(),
			name,
			password_hash: hash_password(&password)?,
			role: Role::Admin,
			created_at: Utc::now(),
		};
		let inserted = db.execute(
			schemas::USERS_INSERT_FIRST_ADMIN,
			vec![
				DbValue::Text(user.id.to_string()),
				email_param(&user.email),
				name_param(user.name.as_ref()),
				DbValue::Text(user.password_hash.expose().to_string()),
				DbValue::Text(user.role.to_string()),
				DbValue::Text(user.created_at.to_rfc3339()),
			],
		)?;
		if inserted == 1 {
			tracing::info!(user_id = %user.id, client_ip = %client_ip, "first admin created");
			return issue_tokens(db, &user, jwt_secret);
		}

		// Lost the race: another first login became admin between the count
		// and the conditional insert. Reload and log in as that account.
		return login_existing(db, jwt_secret, client_ip, &email, &password);
	}

	login_existing(db, jwt_secret, client_ip, &email, &password)
}

fn login_existing(
	db: &Database,
	jwt_secret: &JwtSecret,
	client_ip: &ClientIp,
	email: &Email,
	password: &Password,
) -> Result<SuccessAuthResponse> {
	// Always run Argon2, also for unknown emails, to normalise response
	// latency and prevent user enumeration.
	let stored_user =
		db.get_record::<User>(schemas::USERS_FIND_BY_EMAIL, vec![email_param(email)])?;
	let password_matches = match &stored_user {
		Some(user) => verify_password(password, &user.password_hash),
		None => verify_password(password, &get_dummy_hash()?),
	};
	let user = stored_user.filter(|_| password_matches).ok_or(Error::InvalidCredentials)?;

	tracing::info!(user_id = %user.id, client_ip = %client_ip, "login");
	issue_tokens(db, &user, jwt_secret)
}

/// Register: create an account for an invited email, consume the invite and
/// log the user in. Wrong, missing, legacy, revoked, replayed, or
/// email-mismatched invite tokens all fail with the same generic error.
pub async fn register(
	db: &Database,
	jwt_secret: &JwtSecret,
	client_ip: &ClientIp,
	payload: UserPayload,
) -> Result<SuccessAuthResponse> {
	let UserPayload {
		email,
		password,
		name,
		invite_token,
	} = payload;
	let invite_token = invite_token.ok_or(Error::InvalidCredentials)?;
	let provided_hash = token_hash(invite_token.expose());

	// Hash outside the transaction: Argon2 is CPU work and the transaction
	// holds the single connection mutex. Doing it before the invite check also
	// keeps refusal latency uniform.
	let user = User {
		id: UserId::new(),
		email,
		name,
		password_hash: hash_password(&password)?,
		role: Role::User,
		created_at: Utc::now(),
	};

	db.with_immediate_transaction(|tx| {
		let stored = find_invite_hash(tx, &user.email)?.ok_or(Error::InvalidCredentials)?;
		if !hashes_equal(&provided_hash, &stored) {
			return Err(Error::InvalidCredentials);
		}

		let existing = tx
			.query_row(
				schemas::USERS_FIND_BY_EMAIL,
				params_from_iter(vec![email_param(&user.email)]),
				|_| Ok(()),
			)
			.optional()?;
		if existing.is_some() {
			return Err(Error::InvalidCredentials);
		}

		let inserted = tx.execute(
			schemas::USERS_INSERT,
			params_from_iter(vec![
				DbValue::Text(user.id.to_string()),
				email_param(&user.email),
				name_param(user.name.as_ref()),
				DbValue::Text(user.password_hash.expose().to_string()),
				DbValue::Text(user.role.to_string()),
				DbValue::Text(user.created_at.to_rfc3339()),
			]),
		)?;
		if inserted != 1 {
			return Err(Error::Database("user insert affected no rows".to_string()));
		}

		let consumed = tx.execute(
			schemas::WHITELIST_CONSUME,
			params_from_iter(vec![
				email_param(&user.email),
				DbValue::Text(provided_hash.expose().to_string()),
			]),
		)?;
		if consumed != 1 {
			return Err(Error::InvalidCredentials);
		}

		Ok(())
	})?;

	tracing::info!(user_id = %user.id, client_ip = %client_ip, "registered");
	issue_tokens(db, &user, jwt_secret)
}

/// Logout: revoke the session server-side — the refresh token is deleted and
/// the access token's `jti` goes on a denylist for its remaining lifetime, so
/// a replayed `jwt_token` gets 401 instead of living out its 15-minute TTL.
/// Idempotent: unknown/absent tokens still return Ok.
///
/// The denylist lives in the process-local cache (like reset tokens), so a
/// restart drops it — the residual window it closes is 15 minutes anyway.
pub async fn logout(
	db: &Database,
	cache: &CacheRepository,
	jwt_secret: &JwtSecret,
	access_token: Option<&AccessToken>,
	refresh_token: Option<&RefreshToken>,
) -> Result<()> {
	if let Some(refresh_token) = refresh_token {
		db.execute(
			schemas::REFRESH_TOKENS_DELETE,
			vec![DbValue::Text(token_hash(refresh_token.expose()).expose().to_string())],
		)?;
	}

	// Expired/invalid tokens need no denylist entry; a valid one is denied for
	// only its remaining lifetime, so the map stays small.
	if let Some(access_token) = access_token
		&& let Ok(claims) = verify_access_token(access_token, jwt_secret)
	{
		let remaining = claims.exp.value().saturating_sub(Utc::now().timestamp() as usize) as u64;
		if remaining > 0 {
			cache.set(&format!("deny:{}", claims.jti), "1", remaining)?;
		}
	}

	Ok(())
}

/// Refresh: rotate the refresh token on every use (one-time-use). The token
/// is consumed on use, whether or not it is still valid.
pub async fn refresh(
	db: &Database,
	jwt_secret: &JwtSecret,
	refresh_token: &RefreshToken,
) -> Result<SuccessAuthResponse> {
	let old = db
		.get_record::<RefreshTokenRecord>(
			schemas::REFRESH_TOKENS_TAKE_BY_HASH,
			vec![DbValue::Text(token_hash(refresh_token.expose()).expose().to_string())],
		)?
		.filter(|t| t.expires_at > Utc::now())
		.ok_or(Error::InvalidToken)?;

	let user = db
		.get_record::<User>(
			schemas::USERS_FIND_BY_ID,
			vec![DbValue::Text(old.user_id.to_string())],
		)?
		.ok_or(Error::InvalidToken)?;

	issue_tokens(db, &user, jwt_secret)
}

/// Forgot password: always returns Ok, never reveals whether the email exists.
/// v1 has no email delivery (spec open question): the reset token is created
/// in the in-memory cache only. TODO: send the token by email.
pub async fn forgot_password(db: &Database, cache: &CacheRepository, email: &Email) -> Result<()> {
	if let Some(user) =
		db.get_record::<User>(schemas::USERS_FIND_BY_EMAIL, vec![email_param(email)])?
	{
		let token = insert_reset_token(cache, user.id)?;
		// No email delivery in v1 — logged locally so a self-hosted admin can
		// hand the token to the user. Logs live on the host machine only.
		// The one plaintext escape: `expose`, so `grep expose` finds it.
		tracing::info!(
			user_email = %&user.email.redacted(),
			reset_token = token.expose(),
			"password reset token created (no email delivery in v1)"
		);
	}
	Ok(())
}

/// Reset password: validate token, apply mutation, revoke all sessions.
pub async fn reset_password(
	db: &Database,
	cache: &CacheRepository,
	token: &ResetToken,
	new_password: &Password,
) -> Result<()> {
	// One-time use: consumed whether or not the reset succeeds.
	let user_id = take_reset_token(cache, token)?.ok_or(Error::InvalidToken)?;

	let user = db
		.get_record::<User>(schemas::USERS_FIND_BY_ID, vec![DbValue::Text(user_id.to_string())])?
		.ok_or(Error::InvalidToken)?;

	db.execute(
		schemas::USERS_UPDATE_PASSWORD,
		vec![
			DbValue::Text(hash_password(new_password)?.expose().to_string()),
			DbValue::Text(user.id.to_string()),
		],
	)?;
	revoke_user_sessions(db, user.id)?;

	tracing::info!(user_id = %user.id, "password reset");
	Ok(())
}

// --- Admin: whitelist management ---

/// Admin: invite or reinvite a user. Upserts the email-bound token hash,
/// rotating any previous invite, and returns the plaintext token once.
pub async fn whitelist_invite(db: &Database, email: &Email) -> Result<InviteToken> {
	let (token, hash) = generate_invite_token()?;

	db.execute(
		schemas::WHITELIST_INVITE_UPSERT,
		vec![email_param(email), DbValue::Text(hash.expose().to_string())],
	)?;

	Ok(token)
}

/// Admin: list whitelisted emails.
pub async fn whitelist_list(db: &Database) -> Result<Whitelist> {
	db.get_records::<Email>(schemas::WHITELIST_LIST, vec![])
}

/// Admin: remove a whitelisted email.
pub async fn whitelist_remove(db: &Database, email: &Email) -> Result<()> {
	db.execute(schemas::WHITELIST_REMOVE, vec![email_param(email)])?;
	Ok(())
}

/// Update the display name of the current user.
pub async fn update_name(db: &Database, user_id: UserId, name: &Name) -> Result<()> {
	db.execute(
		schemas::USERS_UPDATE_NAME,
		vec![name_param(Some(name)), DbValue::Text(user_id.to_string())],
	)?;
	Ok(())
}
