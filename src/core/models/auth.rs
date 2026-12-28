//! Auth: the domain types for authentication and users.

use crate::{
	Error, Result,
	config::{JWT_SECRET_MIN_LEN, PASSWORD_MIN_LEN},
	id_newtype, newtype,
	repository::row::{row_datetime, row_datetime_opt, row_uuid, row_uuid_opt},
	safe_newtype,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// --- IDs ---
// Distinct newtypes over Uuid (see `id_newtype!`): the compiler rejects an id
// used where a different id kind is expected. They deref to Uuid and
// serialize as their string.

id_newtype!(
	/// One user's id, as stored on users/refresh_tokens rows and as the JWT
	/// `sub` claim.
	UserId
);

id_newtype!(
	/// One refresh token's row id.
	RefreshTokenId
);

id_newtype!(
	/// One login session's row id, the JWT `sid` claim. Access tokens die once
	/// their session row is gone or its generation changes.
	SessionId
);

id_newtype!(
	/// One preview token's id, the JWT `jti` claim: the web layer stores the
	/// artifact's single live preview id and compares it on each request.
	JwtId
);

// --- Secret types ---
//
// Newtypes over opaque strings via [`safe_newtype`]: no Debug/Display, so
// secrets can never leak through formatting.

safe_newtype! {
	/// Argon2 password hash. Never logged or displayed.
	PasswordHash
}

safe_newtype! {
	/// SHA-256 hash of a bearer token (refresh, reset, setup, or invite). Never
	/// logged or displayed.
	TokenHash
}

safe_newtype! {
	/// Opaque access token (a JWT). Never logged or displayed.
	AccessToken
}

safe_newtype! {
	/// Opaque refresh token issued to the client. Never logged or displayed.
	RefreshToken
}

safe_newtype! {
	/// Opaque password reset token as presented by the client. Never logged
	/// or displayed.
	ResetToken
}

safe_newtype! {
	/// One-time operator handoff token required to create the first admin
	/// while the users table is empty. Generated per startup, printed once by
	/// the server and never stored in plaintext.
	SetupToken
}

safe_newtype! {
	/// Email-bound, single-use invite token shown once to the admin at
	/// invite/reinvite time. Only its hash is stored in the whitelist row.
	InviteToken
}

/// HS256 signing secret for JWTs. Construction enforces the 32-byte minimum,
/// so a value of this type always satisfies the length rule.
#[derive(Clone)]
pub struct JwtSecret(String);

impl JwtSecret {
	pub fn try_new(secret: String) -> Result<Self> {
		if secret.len() < JWT_SECRET_MIN_LEN {
			return Err(Error::Config(format!(
				"jwt secret must be at least {JWT_SECRET_MIN_LEN} bytes"
			)));
		}
		Ok(Self(secret))
	}

	pub fn as_bytes(&self) -> &[u8] {
		self.0.as_bytes()
	}
}

/// Validated plaintext password. Construction is the validation: `try_new`
/// enforces the length rule, and the custom Deserialize below runs that
/// check, so a `Password` in memory always satisfies it. Like [`JwtSecret`],
/// deliberately without Debug/Display/Serialize — the plaintext can never
/// leak through formatting or serialization.
#[derive(Clone)]
pub struct Password(String);

impl Password {
	pub fn try_new(s: &str) -> Result<Self> {
		if s.len() < PASSWORD_MIN_LEN {
			return Err(Error::Auth(format!(
				"password must be at least {PASSWORD_MIN_LEN} characters"
			)));
		}
		Ok(Self(s.to_string()))
	}
}

impl std::ops::Deref for Password {
	type Target = str;
	fn deref(&self) -> &str {
		&self.0
	}
}

impl<'de> Deserialize<'de> for Password {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		Password::try_new(&s).map_err(serde::de::Error::custom)
	}
}

newtype!(
	/// Human display name. Construction is the validation: `try_new` rejects
	/// empty or whitespace-only names, and the custom Deserialize below runs
	/// that check, so a `Name` in memory is always non-empty.
	Name(String),
	derive(Eq, Serialize)
);

impl Name {
	pub fn try_new(name: &str) -> Result<Self> {
		if name.trim().is_empty() {
			return Err(Error::Auth("name must not be empty".to_string()));
		}
		Ok(Self(name.to_string()))
	}
}

impl<'de> Deserialize<'de> for Name {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		Name::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- Numbers ---

newtype!(
	/// A Unix timestamp in seconds, as a JWT `exp`/`iat` claim. Distinct
	/// numbers cannot be swapped: an `exp` where an `iat` belongs does not
	/// compile.
	UnixSeconds(usize),
	derive(Serialize, Deserialize, Copy, Eq)
);

impl UnixSeconds {
	pub const fn new(value: usize) -> Self {
		Self(value)
	}

	pub const fn value(self) -> usize {
		self.0
	}
}

newtype!(
	/// Monotonic per-user session generation, embedded in access, refresh, and
	/// preview tokens and compared against `users.session_version`. A password
	/// reset bumps it, invalidating every token minted before.
	SessionVersion(u32),
	derive(Serialize, Deserialize, Copy, Eq, PartialOrd, Ord, Hash)
);

impl SessionVersion {
	/// Validated at the row/claim boundary: a stored negative or oversized
	/// value cannot become a `SessionVersion`.
	pub fn try_new(raw: i64) -> Result<Self> {
		u32::try_from(raw).map(Self).map_err(|_| Error::Auth("invalid session version".to_string()))
	}

	pub const fn initial() -> Self {
		Self(0)
	}

	pub const fn value(self) -> u32 {
		self.0
	}
}

newtype!(
	/// The client IP the web layer resolved for one request: the socket
	/// address, or the value a trusted reverse proxy reported (see
	/// `middleware.rs::trusted_client_ip`). Construction goes through
	/// [`ClientIp::from_ip`], which takes a parsed `IpAddr`, so the value is
	/// always a real IP — never a client-supplied header string.
	ClientIp(String)
);

impl ClientIp {
	pub fn from_ip(ip: std::net::IpAddr) -> Self {
		Self(ip.to_string())
	}
}

// --- Domain structs ---

/// Whitelist: invited emails. An entry is "consumed" by deleting it once the
/// account is created.
pub type Whitelist = Vec<Email>;

newtype!(
	/// Validated email address. Construction is the validation: `FromStr`
	/// rejects malformed addresses and lowercases the result, and the custom
	/// Deserialize below runs that check, so an `Email` in memory is always
	/// well-formed.
	Email(String),
	derive(Eq, Serialize)
);

impl std::str::FromStr for Email {
	type Err = Error;

	/// Stored lowercased: lookups (login, whitelist) match case-insensitively.
	fn from_str(s: &str) -> Result<Self> {
		let Some((local, domain)) = s.split_once('@') else {
			return Err(Error::Auth("invalid email".to_string()));
		};
		if local.is_empty() || !domain.contains('.') || s.contains(' ') {
			return Err(Error::Auth("invalid email".to_string()));
		}
		Ok(Self(s.to_lowercase()))
	}
}

impl<'de> Deserialize<'de> for Email {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		s.parse().map_err(serde::de::Error::custom)
	}
}

impl Email {
	/// Partially redacted form for logs: the first two characters of the local
	/// part and the last two of the domain before its first dot
	/// (`ma***@***le.org`). Operators can still tell accounts apart without the
	/// log carrying the full address.
	pub fn redacted(&self) -> String {
		let (local, domain) = self.0.split_once('@').unwrap_or((self.0.as_str(), ""));
		let (sld, rest) = domain.split_once('.').unwrap_or((domain, ""));
		let head: String = local.chars().take(2).collect();
		let tail: String = sld.chars().skip(sld.chars().count().saturating_sub(2)).collect();
		let mut out = String::with_capacity(self.0.len());
		out.push_str(&head);
		out.push_str("***@***");
		out.push_str(&tail);
		if !rest.is_empty() {
			out.push('.');
			out.push_str(rest);
		}
		out
	}
}

/// The authenticated caller a handler acts for, as the auth middleware
/// resolved it: the id for ownership checks, the email for redacted log
/// attribution (`Email::redacted`).
#[derive(Clone)]
pub struct Caller {
	pub id: UserId,
	pub email: Email,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
	Admin,
	User,
}

impl std::fmt::Display for Role {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::Admin => write!(f, "admin"),
			Self::User => write!(f, "user"),
		}
	}
}

impl std::str::FromStr for Role {
	type Err = String;

	fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
		match s {
			"admin" => Ok(Self::Admin),
			"user" => Ok(Self::User),
			_ => Err(format!("Invalid Role: {}", s)),
		}
	}
}

#[derive(Clone, Serialize, Deserialize)]
pub struct User {
	pub id: UserId,
	pub email: Email,
	pub name: Option<Name>,
	pub password_hash: PasswordHash,
	pub role: Role,
	pub session_version: SessionVersion,
	pub created_at: DateTime<Utc>,
}

/// A user id plus email row, for background jobs that iterate every account:
/// the id for ownership checks, the email for redacted log attribution
/// (`Email::redacted`).
#[derive(Debug, Clone)]
pub struct UserRow {
	pub id: UserId,
	pub email: Email,
}

impl TryFrom<&rusqlite::Row<'_>> for UserRow {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(UserRow {
			id: row_uuid(row, "id")?.into(),
			email: row.get::<_, String>("email")?.parse()?,
		})
	}
}

// Clone: the web middleware inserts Claims into request extensions (http
// crate requires Clone + Send + Sync + 'static).
#[derive(Clone, Serialize, Deserialize)]
pub struct Claims {
	pub sub: UserId,
	pub email: Email,
	pub name: Option<Name>,
	pub exp: UnixSeconds,
	pub iat: UnixSeconds,
	/// The allowlisted login session this token belongs to. Required, so tokens
	/// minted before sessions existed fail closed.
	pub sid: SessionId,
	/// The user's session generation at mint time. Required, so tokens minted
	/// before session versions existed fail closed.
	pub sv: SessionVersion,
}

/// One live login session: the allowlist row an access token's `sid` must
/// resolve to. Refresh tokens belong to it; deleting it revokes the whole
/// session at once.
#[derive(Debug, Clone)]
pub struct UserSession {
	pub id: SessionId,
	pub user_id: UserId,
	pub session_version: SessionVersion,
	pub expires_at: DateTime<Utc>,
	pub absolute_expires_at: DateTime<Utc>,
	pub created_at: DateTime<Utc>,
}

impl UserSession {
	pub fn new(
		user_id: UserId,
		session_version: SessionVersion,
		expires_at: DateTime<Utc>,
		absolute_expires_at: DateTime<Utc>,
	) -> Self {
		Self {
			id: SessionId::new(),
			user_id,
			session_version,
			expires_at,
			absolute_expires_at,
			created_at: Utc::now(),
		}
	}

	pub fn is_live(&self, now: DateTime<Utc>) -> bool {
		self.expires_at > now && self.absolute_expires_at > now
	}
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RefreshTokenRecord {
	pub id: RefreshTokenId,
	pub user_id: UserId,
	pub token_hash: TokenHash,
	pub expires_at: DateTime<Utc>,
	pub created_at: DateTime<Utc>,
	pub session_version: SessionVersion,
	pub session_id: SessionId,
	pub consumed_at: Option<DateTime<Utc>>,
}

/// One stored password reset token row (internal; never serialized to the wire).
#[derive(Clone)]
pub struct PasswordResetTokenRecord {
	pub user_id: UserId,
	pub token_hash: TokenHash,
	pub session_version: SessionVersion,
	pub expires_at: DateTime<Utc>,
	pub created_at: DateTime<Utc>,
}

// --- Row decoding ---
//
// SQL lives in repository/schemas.rs; these impls decode its SELECT rows.
// Every cell goes through the domain type: Email/Name re-validate, Role parses
// through FromStr, timestamps are RFC-3339 TEXT.

impl TryFrom<&rusqlite::Row<'_>> for User {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		let name: Option<String> = row.get("name")?;

		Ok(User {
			id: row_uuid(row, "id")?.into(),
			email: row.get::<_, String>("email")?.parse()?,
			name: match name {
				Some(n) => Some(Name::try_new(&n)?),
				None => None,
			},
			password_hash: PasswordHash::new(row.get("password_hash")?),
			role: row.get::<_, String>("role")?.parse().map_err(Error::Auth)?,
			session_version: SessionVersion::try_new(row.get::<_, i64>("session_version")?)?,
			created_at: row_datetime(row, "created_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for RefreshTokenRecord {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		let session_version: Option<i64> = row.get("session_version")?;
		let session_id: Option<SessionId> = row_uuid_opt(row, "session_id")?.map(SessionId::from);
		Ok(RefreshTokenRecord {
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			token_hash: TokenHash::new(row.get("token_hash")?),
			expires_at: row_datetime(row, "expires_at")?,
			created_at: row_datetime(row, "created_at")?,
			session_version: session_version
				.ok_or(Error::InvalidToken)
				.and_then(|raw| SessionVersion::try_new(raw).map_err(|_| Error::InvalidToken))?,
			session_id: session_id.ok_or(Error::InvalidToken)?,
			consumed_at: row_datetime_opt(row, "consumed_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for PasswordResetTokenRecord {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(PasswordResetTokenRecord {
			user_id: row_uuid(row, "user_id")?.into(),
			token_hash: TokenHash::new(row.get("token_hash")?),
			session_version: SessionVersion::try_new(row.get::<_, i64>("session_version")?)
				.map_err(|_| Error::InvalidToken)?,
			expires_at: row_datetime(row, "expires_at")?,
			created_at: row_datetime(row, "created_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for UserSession {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(UserSession {
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			session_version: SessionVersion::try_new(row.get::<_, i64>("session_version")?)?,
			expires_at: row_datetime(row, "expires_at")?,
			absolute_expires_at: row_datetime(row, "absolute_expires_at")?,
			created_at: row_datetime(row, "created_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for Email {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		row.get::<_, String>(0)?.parse()
	}
}

// --- Request/response shapes ---

/// Raw request shape for register. No Debug: the payload contains the
/// plaintext password. `invite_token` is required at runtime; a missing one
/// refuses with the same generic error as a wrong token.
#[derive(Clone, Deserialize)]
pub struct UserPayload {
	pub email: Email,
	pub password: Password,
	pub name: Option<Name>,
	pub invite_token: Option<InviteToken>,
}

/// Raw request shape for login. No Debug: the payload contains the plaintext
/// password. `setup_token` is required only while the users table is empty;
/// `name` is stored on the first admin in the same insert.
#[derive(Clone, Deserialize)]
pub struct LoginPayload {
	pub email: Email,
	pub password: Password,
	pub setup_token: Option<SetupToken>,
	pub name: Option<Name>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ForgotPayload {
	pub email: Email,
}

/// Raw request shape for password reset. No Debug: the payload contains the
/// plaintext password.
#[derive(Clone, Deserialize)]
pub struct ResetPayload {
	pub token: String,
	pub password: Password,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WhitelistEmailPayload {
	pub email: Email,
}

// No Debug: the payload carries a secret (a provider API key).
#[derive(Clone, Deserialize)]
pub struct ProviderKeyPayload {
	pub api_key: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NamePayload {
	pub name: Name,
}

/// What login/register/refresh return: the tokens to set as cookies.
#[derive(Clone)]
pub struct SuccessAuthResponse {
	pub access_token: AccessToken,
	pub refresh_token: RefreshToken,
}

#[cfg(test)]
#[path = "auth.test.rs"]
mod tests;
