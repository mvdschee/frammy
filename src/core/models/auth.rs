use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// --- ID aliases ---
// IDs are plain UUIDs, not newtypes. The type alias makes intent visible
// without adding a wrapper type for every ID.

pub type UserId = Uuid;
pub type RefreshTokenId = Uuid;
pub type PasswordResetTokenId = Uuid;

// --- Secret types (hand-written, no Debug/Display) ---

/// Argon2 password hash. Never logged or displayed.
#[derive(Clone)]
pub struct PasswordHash(String);

impl PasswordHash {
	pub fn new(hash: String) -> Self {
		Self(hash)
	}
}

impl std::ops::Deref for PasswordHash {
	type Target = str;
	fn deref(&self) -> &str {
		&self.0
	}
}

/// SHA-256 hash of a refresh token or password reset token. Never logged or displayed.
#[derive(Clone)]
pub struct TokenHash(String);

impl TokenHash {
	pub fn new(hash: String) -> Self {
		Self(hash)
	}
}

impl std::ops::Deref for TokenHash {
	type Target = str;
	fn deref(&self) -> &str {
		&self.0
	}
}

// --- Domain structs ---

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

	fn from_str(s: &str) -> Result<Self, Self::Err> {
		match s {
			"admin" => Ok(Self::Admin),
			"user" => Ok(Self::User),
			_ => Err(format!("Invalid Role: {}", s)),
		}
	}
}

#[derive(Clone)]
pub struct User {
	pub id: UserId,
	pub email: String,
	pub name: Option<String>,
	pub password_hash: PasswordHash,
	pub role: Role,
	pub created_at: DateTime<Utc>,
}

#[derive(Clone)]
pub struct RefreshToken {
	pub id: RefreshTokenId,
	pub user_id: UserId,
	pub token_hash: TokenHash,
	pub expires_at: DateTime<Utc>,
	pub created_at: DateTime<Utc>,
}

#[derive(Clone)]
pub struct PasswordResetToken {
	pub id: PasswordResetTokenId,
	pub user_id: UserId,
	pub token_hash: TokenHash,
	pub expires_at: DateTime<Utc>,
	pub created_at: DateTime<Utc>,
}
