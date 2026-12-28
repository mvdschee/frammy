use crate::{
	Error, Result,
	core::models::auth::{
		AccessToken, Claims, ClientIp, Email, InviteToken, JwtSecret, LoginPayload, Name, Password,
		PasswordHash, PasswordResetTokenRecord, RefreshToken, RefreshTokenId, RefreshTokenRecord,
		ResetToken, Role, SessionId, SessionVersion, SetupToken, SuccessAuthResponse, TokenHash,
		UnixSeconds, User, UserId, UserPayload, UserSession, Whitelist,
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::limits::AsyncGate,
};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use tokio::task::spawn_blocking;
use uuid::Uuid;

// --- Constants ---
// Public: the web layer gives its auth cookies the same lifetime as the
// tokens they carry.
pub const ACCESS_TOKEN_TTL_SECS: usize = 15 * 60;
pub const REFRESH_TOKEN_TTL_DAYS: i64 = 7;
const SESSION_ABSOLUTE_TTL_DAYS: i64 = 30;
const RESET_TOKEN_TTL_SECS: u64 = 60 * 60;
const INVITE_TTL_DAYS: i64 = 7;

// --- In-memory state ---
//
// Single-binary deployment; rate limiting is web-layer policy
// (services/web/rate_limit.rs), not domain logic.

// --- Password reset tokens (SQLite) ---
//
// One row per account keyed by user_id: issuing a new reset token replaces
// the previous one. Only the SHA-256 hash is stored, bound to the session
// generation it was issued under.

fn issue_reset_token(db: &Database, user: &User) -> Result<ResetToken> {
	let token = ResetToken::new(Uuid::new_v4().to_string());
	let now = Utc::now();
	let expires_at = now + ChronoDuration::seconds(RESET_TOKEN_TTL_SECS as i64);
	db.execute(
		schemas::PASSWORD_RESET_TOKENS_UPSERT,
		vec![
			DbValue::Text(user.id.to_string()),
			DbValue::Text(token_hash(token.expose()).expose().to_string()),
			DbValue::Integer(user.session_version.value() as i64),
			DbValue::Text(expires_at.to_rfc3339()),
			DbValue::Text(now.to_rfc3339()),
		],
	)?;
	Ok(token)
}

fn find_reset_token_in_tx(
	conn: &Connection,
	hash: &TokenHash,
) -> Result<Option<PasswordResetTokenRecord>> {
	let mut stmt = conn.prepare(schemas::PASSWORD_RESET_TOKENS_FIND_BY_HASH)?;
	let mut rows = stmt.query(params_from_iter(vec![DbValue::Text(hash.expose().to_string())]))?;
	match rows.next()? {
		Some(row) => Ok(Some(PasswordResetTokenRecord::try_from(row)?)),
		None => Ok(None),
	}
}

// --- Helpers ---

// Pre-computed dummy Argon2 hash used to normalise response latency when no
// user record exists (timing oracle for email enumeration, see spec 01-auth).
// The input is a constant, so hashing cannot fail; a failed attempt is not
// cached and the next call recomputes.
static DUMMY_HASH: OnceLock<PasswordHash> = OnceLock::new();

/// Concurrent Argon2 jobs allowed across the process.
const MAX_CONCURRENT_PASSWORD_HASHES: usize = 4;
static PASSWORD_GATE: OnceLock<AsyncGate> = OnceLock::new();

fn password_gate() -> &'static AsyncGate {
	PASSWORD_GATE.get_or_init(|| AsyncGate::new(MAX_CONCURRENT_PASSWORD_HASHES))
}

/// Runs one Argon2 job on the blocking pool, bounded by the password work
/// gate so concurrent logins cannot exhaust every runtime worker.
async fn run_password_work<T: Send + 'static>(
	job: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
	let permit = password_gate().acquire().await?;
	spawn_blocking(move || {
		let _permit = permit;
		job()
	})
	.await
	.map_err(|e| {
		tracing::error!("password hashing task failed: {e}");
		Error::Unknown
	})
}

async fn get_dummy_hash() -> Result<PasswordHash> {
	if let Some(hash) = DUMMY_HASH.get() {
		return Ok(hash.clone());
	}

	let hash = run_password_work(|| {
		Argon2::default()
			.hash_password(b"frammy-dummy-constant-work")
			.map(|h| PasswordHash::new(h.to_string()))
			.map_err(|e| Error::Auth(e.to_string()))
	})
	.await??;

	Ok(DUMMY_HASH.get_or_init(|| hash).clone())
}

async fn hash_password(password: &Password) -> Result<PasswordHash> {
	let password = password.clone();
	run_password_work(move || {
		Argon2::default()
			.hash_password(password.as_bytes())
			.map(|h| PasswordHash::new(h.to_string()))
			.map_err(|e| Error::Auth(e.to_string()))
	})
	.await?
}

async fn verify_password(password: &Password, hash: &PasswordHash) -> Result<bool> {
	let password = password.clone();
	let hash = hash.clone();
	run_password_work(move || {
		Argon2::default().verify_password(password.as_bytes(), hash.expose()).is_ok()
	})
	.await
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
/// `None` means no row, a legacy `NULL` invite, or an expired invite; all
/// cannot register.
fn find_invite_hash(
	tx: &Connection,
	email: &Email,
	now: DateTime<Utc>,
) -> Result<Option<TokenHash>> {
	let stored = tx
		.query_row(
			schemas::WHITELIST_FIND_TOKEN_BY_EMAIL,
			params_from_iter(vec![email_param(email)]),
			|row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)),
		)
		.optional()?;
	let Some((Some(hash), Some(expires_at))) = stored else {
		return Ok(None);
	};
	let expires_at = DateTime::parse_from_rfc3339(&expires_at)
		.map(|dt| dt.with_timezone(&Utc))
		.map_err(|e| Error::Database(format!("invalid timestamp in column `expires_at`: {e}")))?;
	if expires_at <= now {
		return Ok(None);
	}
	Ok(Some(TokenHash::new(hash)))
}

// --- Access tokens (JWT, HS256, 15 min) ---
fn create_access_token(
	user: &User,
	session_id: SessionId,
	jwt_secret: &JwtSecret,
) -> Result<AccessToken> {
	let now = Utc::now().timestamp() as usize;
	let claims = Claims {
		sub: user.id,
		email: user.email.clone(),
		name: user.name.clone(),
		exp: UnixSeconds::new(now + ACCESS_TOKEN_TTL_SECS),
		iat: UnixSeconds::new(now),
		sid: session_id,
		sv: user.session_version,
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

/// Authenticates an access token against the live session allowlist:
/// signature and claim validation, the session row's existence, ownership and
/// expiry, and the user's current session version. Every failure reads as
/// [`Error::InvalidToken`] so callers cannot distinguish unknown, deleted,
/// expired, or stale sessions.
pub fn verify_session(
	db: &Database,
	token: &AccessToken,
	jwt_secret: &JwtSecret,
) -> Result<(Claims, User)> {
	let claims = verify_access_token(token, jwt_secret)?;
	let session = db
		.get_record::<UserSession>(
			schemas::SESSIONS_FIND_BY_ID,
			vec![DbValue::Text(claims.sid.to_string())],
		)?
		.ok_or(Error::InvalidToken)?;
	if session.user_id != claims.sub
		|| session.session_version != claims.sv
		|| !session.is_live(Utc::now())
	{
		return Err(Error::InvalidToken);
	}

	let user = db
		.get_record::<User>(schemas::USERS_FIND_BY_ID, vec![DbValue::Text(claims.sub.to_string())])?
		.ok_or(Error::InvalidToken)?;
	if user.session_version != claims.sv {
		return Err(Error::InvalidToken);
	}
	Ok((claims, user))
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

// --- Sessions (allowlist) and refresh tokens (opaque UUID, hashed, one-time-use) ---

fn create_session(user: &User) -> UserSession {
	let now = Utc::now();
	let expires_at = now + ChronoDuration::days(REFRESH_TOKEN_TTL_DAYS);
	let absolute_expires_at = now + ChronoDuration::days(SESSION_ABSOLUTE_TTL_DAYS);
	UserSession::new(user.id, user.session_version, expires_at, absolute_expires_at)
}

fn insert_session(conn: &Connection, session: &UserSession) -> Result<()> {
	let inserted = conn.execute(
		schemas::SESSIONS_INSERT,
		params_from_iter(vec![
			DbValue::Text(session.id.to_string()),
			DbValue::Text(session.user_id.to_string()),
			DbValue::Integer(session.session_version.value() as i64),
			DbValue::Text(session.expires_at.to_rfc3339()),
			DbValue::Text(session.absolute_expires_at.to_rfc3339()),
			DbValue::Text(session.created_at.to_rfc3339()),
		]),
	)?;
	if inserted != 1 {
		return Err(Error::Database("session insert affected no rows".to_string()));
	}
	Ok(())
}

fn find_session_in_tx(conn: &Connection, id: SessionId) -> Result<Option<UserSession>> {
	let mut stmt = conn.prepare(schemas::SESSIONS_FIND_BY_ID)?;
	let mut rows = stmt.query(params_from_iter(vec![DbValue::Text(id.to_string())]))?;
	match rows.next()? {
		Some(row) => Ok(Some(UserSession::try_from(row)?)),
		None => Ok(None),
	}
}

fn extend_session_in_tx(
	conn: &Connection,
	session: &UserSession,
	expires_at: DateTime<Utc>,
) -> Result<()> {
	let updated = conn.execute(
		schemas::SESSIONS_EXTEND,
		params_from_iter(vec![
			DbValue::Text(session.id.to_string()),
			DbValue::Text(expires_at.to_rfc3339()),
			DbValue::Text(session.user_id.to_string()),
		]),
	)?;
	if updated != 1 {
		return Err(Error::InvalidToken);
	}
	Ok(())
}

fn build_refresh_token(
	user: &User,
	session_id: SessionId,
	expires_at: DateTime<Utc>,
) -> (RefreshToken, RefreshTokenRecord) {
	let token = Uuid::new_v4().to_string();
	let now = Utc::now();
	let record = RefreshTokenRecord {
		id: RefreshTokenId::new(),
		user_id: user.id,
		token_hash: token_hash(&token),
		expires_at,
		created_at: now,
		session_version: user.session_version,
		session_id,
		consumed_at: None,
	};
	(RefreshToken::new(token), record)
}

fn insert_refresh_token(conn: &Connection, record: &RefreshTokenRecord) -> Result<()> {
	let inserted = conn.execute(
		schemas::REFRESH_TOKENS_INSERT,
		params_from_iter(vec![
			DbValue::Text(record.id.to_string()),
			DbValue::Text(record.user_id.to_string()),
			DbValue::Text(record.token_hash.expose().to_string()),
			DbValue::Text(record.expires_at.to_rfc3339()),
			DbValue::Text(record.created_at.to_rfc3339()),
			DbValue::Integer(record.session_version.value() as i64),
			DbValue::Text(record.session_id.to_string()),
		]),
	)?;
	if inserted != 1 {
		return Err(Error::Database("refresh token insert affected no rows".to_string()));
	}
	Ok(())
}

fn find_refresh_token_in_tx(
	conn: &Connection,
	hash: &TokenHash,
) -> Result<Option<RefreshTokenRecord>> {
	let mut stmt = conn.prepare(schemas::REFRESH_TOKENS_FIND_BY_HASH)?;
	let mut rows = stmt.query(params_from_iter(vec![DbValue::Text(hash.expose().to_string())]))?;
	match rows.next()? {
		Some(row) => match RefreshTokenRecord::try_from(row) {
			Ok(record) => Ok(Some(record)),
			// A legacy row without a session version or session id is deleted
			// and reported as an invalid token.
			Err(Error::InvalidToken) => {
				conn.execute(
					schemas::REFRESH_TOKENS_DELETE,
					params_from_iter(vec![DbValue::Text(hash.expose().to_string())]),
				)?;
				Ok(None)
			},
			Err(e) => Err(e),
		},
		None => Ok(None),
	}
}

fn mark_refresh_token_consumed_in_tx(
	conn: &Connection,
	record: &RefreshTokenRecord,
	now: DateTime<Utc>,
) -> Result<()> {
	let updated = conn.execute(
		schemas::REFRESH_TOKENS_MARK_CONSUMED,
		params_from_iter(vec![
			DbValue::Text(record.id.to_string()),
			DbValue::Text(now.to_rfc3339()),
		]),
	)?;
	if updated != 1 {
		return Err(Error::InvalidToken);
	}
	Ok(())
}

fn find_user_in_tx(conn: &Connection, user_id: UserId) -> Result<Option<User>> {
	let mut stmt = conn.prepare(schemas::USERS_FIND_BY_ID)?;
	let mut rows = stmt.query(params_from_iter(vec![DbValue::Text(user_id.to_string())]))?;
	match rows.next()? {
		Some(row) => Ok(Some(User::try_from(row)?)),
		None => Ok(None),
	}
}

/// Redacted log identity for code that holds only a user id: the account's
/// email through `Email::redacted` (`ma***@***le.org`), or the raw id when
/// the row is already gone. Best-effort: it feeds log lines only, so a
/// lookup failure falls back to the id instead of failing the caller.
pub fn redacted_email(db: &Database, user_id: UserId) -> String {
	db.get_record::<Email>(
		schemas::USERS_FIND_EMAIL_BY_ID,
		vec![DbValue::Text(user_id.to_string())],
	)
	.ok()
	.flatten()
	.map(|email| email.redacted())
	.unwrap_or_else(|| user_id.to_string())
}

fn issue_tokens(db: &Database, user: &User, jwt_secret: &JwtSecret) -> Result<SuccessAuthResponse> {
	let session = create_session(user);
	let access_token = create_access_token(user, session.id, jwt_secret)?;
	let (refresh_token, record) = build_refresh_token(user, session.id, session.expires_at);
	db.with_immediate_transaction(|conn| {
		insert_session(conn, &session)?;
		insert_refresh_token(conn, &record)?;
		Ok(())
	})?;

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
			let _ = verify_password(&password, &get_dummy_hash().await?).await?;
			return Err(Error::InvalidToken);
		}

		let user = User {
			id: UserId::new(),
			email: email.clone(),
			name,
			password_hash: hash_password(&password).await?,
			role: Role::Admin,
			session_version: SessionVersion::initial(),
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
				DbValue::Integer(user.session_version.value() as i64),
				DbValue::Text(user.created_at.to_rfc3339()),
			],
		)?;
		if inserted == 1 {
			tracing::info!(user_email = %user.email.redacted(), client_ip = %client_ip, "first admin created");
			return issue_tokens(db, &user, jwt_secret);
		}

		// Lost the race: another first login became admin between the count
		// and the conditional insert. Reload and log in as that account.
		return login_existing(db, jwt_secret, client_ip, &email, &password).await;
	}

	login_existing(db, jwt_secret, client_ip, &email, &password).await
}

async fn login_existing(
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
		Some(user) => verify_password(password, &user.password_hash).await?,
		None => verify_password(password, &get_dummy_hash().await?).await?,
	};
	let user = stored_user.filter(|_| password_matches).ok_or(Error::InvalidCredentials)?;

	tracing::info!(user_email = %user.email.redacted(), client_ip = %client_ip, "login");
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
		password_hash: hash_password(&password).await?,
		role: Role::User,
		session_version: SessionVersion::initial(),
		created_at: Utc::now(),
	};

	db.with_immediate_transaction(|tx| {
		let stored =
			find_invite_hash(tx, &user.email, user.created_at)?.ok_or(Error::InvalidCredentials)?;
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
				DbValue::Integer(user.session_version.value() as i64),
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

	tracing::info!(user_email = %user.email.redacted(), client_ip = %client_ip, "registered");
	issue_tokens(db, &user, jwt_secret)
}

/// Logout: revoke the session server-side. The allowlist row is deleted in
/// one transaction, cascading its refresh tokens, so every access token in
/// that session (including earlier rotations) gets 401 immediately and the
/// revocation survives restarts. Idempotent: unknown/absent tokens still
/// return Ok.
pub async fn logout(
	db: &Database,
	jwt_secret: &JwtSecret,
	access_token: Option<&AccessToken>,
	refresh_token: Option<&RefreshToken>,
) -> Result<()> {
	let refresh_hash = refresh_token.map(|token| token_hash(token.expose()));
	let claims = access_token.and_then(|token| verify_access_token(token, jwt_secret).ok());

	db.with_immediate_transaction(|tx| {
		if let Some(claims) = &claims {
			tx.execute(
				schemas::SESSIONS_DELETE,
				params_from_iter(vec![
					DbValue::Text(claims.sid.to_string()),
					DbValue::Text(claims.sub.to_string()),
				]),
			)?;
		}
		if let Some(hash) = &refresh_hash {
			tx.execute(
				schemas::SESSIONS_DELETE_BY_REFRESH_HASH,
				params_from_iter(vec![DbValue::Text(hash.expose().to_string())]),
			)?;
			// Covers legacy refresh rows with no session id.
			tx.execute(
				schemas::REFRESH_TOKENS_DELETE,
				params_from_iter(vec![DbValue::Text(hash.expose().to_string())]),
			)?;
		}
		Ok(())
	})
}

/// Refresh: rotate the refresh token inside its allowlisted session. The
/// token is marked consumed on use, whether or not it is still valid. A
/// consumed token presented again while unexpired is replay: its whole session
/// is revoked (cascading the remaining refresh chain). Expired, retired, or
/// stale-generation tokens yield the generic invalid-token error.
pub async fn refresh(
	db: &Database,
	jwt_secret: &JwtSecret,
	refresh_token: &RefreshToken,
) -> Result<SuccessAuthResponse> {
	let provided_hash = token_hash(refresh_token.expose());
	let issued = db.with_immediate_transaction(|tx| {
		let Some(old) = find_refresh_token_in_tx(tx, &provided_hash)? else {
			return Ok(None);
		};
		let now = Utc::now();
		if old.consumed_at.is_some() {
			if old.expires_at > now {
				tx.execute(
					schemas::SESSIONS_DELETE,
					params_from_iter(vec![
						DbValue::Text(old.session_id.to_string()),
						DbValue::Text(old.user_id.to_string()),
					]),
				)?;
				// Log-attribution only: a lookup failure must not undo the
				// session revocation above, so it never propagates.
				let user_email = find_user_in_tx(tx, old.user_id)
					.ok()
					.flatten()
					.map(|user| user.email.redacted())
					.unwrap_or_else(|| old.user_id.to_string());
				tracing::warn!(
					user_email = %user_email,
					session_id = %old.session_id,
					"refresh token replay detected; session revoked"
				);
			}
			return Ok(None);
		}
		mark_refresh_token_consumed_in_tx(tx, &old, now)?;
		if old.expires_at <= now {
			return Ok(None);
		}
		let Some(session) = find_session_in_tx(tx, old.session_id)? else {
			return Ok(None);
		};
		if session.user_id != old.user_id
			|| session.session_version != old.session_version
			|| !session.is_live(now)
		{
			return Ok(None);
		}
		let Some(user) = find_user_in_tx(tx, old.user_id)? else {
			return Ok(None);
		};
		if user.session_version != session.session_version {
			return Ok(None);
		}

		let sliding = now + ChronoDuration::days(REFRESH_TOKEN_TTL_DAYS);
		let expires_at = sliding.min(session.absolute_expires_at);
		extend_session_in_tx(tx, &session, expires_at)?;
		let access_token = create_access_token(&user, session.id, jwt_secret)?;
		let (refresh_token, record) = build_refresh_token(&user, session.id, expires_at);
		insert_refresh_token(tx, &record)?;
		Ok(Some(SuccessAuthResponse {
			access_token,
			refresh_token,
		}))
	})?;

	issued.ok_or(Error::InvalidToken)
}

/// Forgot password: always returns Ok, never reveals whether the email exists.
/// v1 has no email delivery (spec open question): the reset token is stored
/// hashed in the database only. TODO: send the token by email.
pub async fn forgot_password(db: &Database, email: &Email) -> Result<()> {
	if let Some(user) =
		db.get_record::<User>(schemas::USERS_FIND_BY_EMAIL, vec![email_param(email)])?
	{
		let token = issue_reset_token(db, &user)?;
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

/// Reset password: validate token, apply the password change, bump the
/// session version and delete sessions, refresh tokens, and reset tokens in
/// one transaction. The token is hash-only and bound to the session
/// generation it was issued under; a version bump invalidates leftovers.
pub async fn reset_password(
	db: &Database,
	token: &ResetToken,
	new_password: &Password,
) -> Result<()> {
	let provided_hash = token_hash(token.expose());

	// Argon2 is CPU work: hash before taking the connection mutex.
	let password_hash = hash_password(new_password).await?;

	let user_email = db.with_immediate_transaction(|tx| -> Result<Email> {
		let Some(record) = find_reset_token_in_tx(tx, &provided_hash)? else {
			return Err(Error::InvalidToken);
		};
		if record.expires_at <= Utc::now() {
			return Err(Error::InvalidToken);
		}
		let Some(user) = find_user_in_tx(tx, record.user_id)? else {
			return Err(Error::InvalidToken);
		};
		if user.session_version != record.session_version {
			return Err(Error::InvalidToken);
		}
		let updated = tx.execute(
			schemas::USERS_UPDATE_PASSWORD,
			params_from_iter(vec![
				DbValue::Text(password_hash.expose().to_string()),
				DbValue::Text(user.id.to_string()),
			]),
		)?;
		if updated != 1 {
			return Err(Error::InvalidToken);
		}
		tx.execute(
			schemas::SESSIONS_DELETE_BY_USER,
			params_from_iter(vec![DbValue::Text(user.id.to_string())]),
		)?;
		tx.execute(
			schemas::REFRESH_TOKENS_DELETE_BY_USER,
			params_from_iter(vec![DbValue::Text(user.id.to_string())]),
		)?;
		tx.execute(
			schemas::PASSWORD_RESET_TOKENS_DELETE_BY_USER,
			params_from_iter(vec![DbValue::Text(user.id.to_string())]),
		)?;
		Ok(user.email)
	})?;

	tracing::info!(user_email = %user_email.redacted(), "password reset");
	Ok(())
}

// --- Admin: whitelist management ---

/// Admin: invite or reinvite a user. Upserts the email-bound token hash with a
/// seven-day expiry, rotating any previous invite, and returns the plaintext
/// token once.
pub async fn whitelist_invite(db: &Database, email: &Email) -> Result<InviteToken> {
	let (token, hash) = generate_invite_token()?;
	let expires_at = Utc::now() + ChronoDuration::days(INVITE_TTL_DAYS);

	db.execute(
		schemas::WHITELIST_INVITE_UPSERT,
		vec![
			email_param(email),
			DbValue::Text(hash.expose().to_string()),
			DbValue::Text(expires_at.to_rfc3339()),
		],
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

#[cfg(test)]
#[path = "auth.test.rs"]
mod tests;
