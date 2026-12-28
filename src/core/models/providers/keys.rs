//! Providers: the provider API key and configured providers types.

use crate::{
	Error, Result,
	core::models::auth::UserId,
	newtype,
	repository::row::{row_datetime, row_uuid},
	safe_newtype,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Longest provider id accepted from configuration or a request.
pub const PROVIDER_ID_MAX_CHARS: usize = 64;
/// Longest provider API key accepted from a request.
pub const PROVIDER_API_KEY_MAX_CHARS: usize = 512;
/// Most provider keys one account may store.
pub const MAX_PROVIDER_KEYS_PER_USER: usize = 32;
/// The provider id of the locally served models (the `LOCAL_MODELS_URL`
/// endpoint, OpenAI-compatible; no api key required). The manual local-only
/// compaction always picks this provider.
pub const LOCAL_PROVIDER_ID: &str = "local";

/// Stored provider API key. Never logged, never returned by the API.
safe_newtype! {
	/// OpenRouter (or other provider) API key. Never logged or displayed.
	ProviderApiKey
}

impl ProviderApiKey {
	/// Construction is the validation for a user-supplied key: trimmed,
	/// non-empty, bounded. The unchecked [`ProviderApiKey::new`] stays for
	/// the internal no-key sentinel (providers that need no key, like `local`).
	pub fn try_new(raw: &str) -> Result<Self> {
		let key = raw.trim();
		if key.is_empty() {
			return Err(Error::Chat("api key must not be empty".to_string()));
		}
		if key.chars().count() > PROVIDER_API_KEY_MAX_CHARS {
			return Err(Error::Chat(format!(
				"api key must not exceed {PROVIDER_API_KEY_MAX_CHARS} characters"
			)));
		}
		Ok(Self(key.to_string()))
	}
}

/// The providers a user has configured, as `"openrouter"`-style ids.
pub type ConfiguredProviders = Vec<ConfiguredProvider>;

/// A configured provider id as stored in the keys table.
#[derive(Debug, Clone)]
pub struct ConfiguredProvider(pub ProviderId);

impl TryFrom<&rusqlite::Row<'_>> for ConfiguredProvider {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Self(ProviderId::try_new(&row.get::<_, String>(0)?)?))
	}
}

newtype!(
	/// Whether a provider's API key is stored. Semantic bool: a swap with
	/// any other boolean does not compile.
	KeySet(bool),
	derive(Serialize, Copy, Eq)
);

impl KeySet {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn value(self) -> bool {
		self.0
	}
}

/// Presence report returned by the API instead of the key itself.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderKeyStatus {
	pub provider: ProviderId,
	pub set: KeySet,
}

/// One stored key row (internal; never serialized to the wire).
pub struct ProviderKeyRecord {
	pub user_id: UserId,
	pub provider: ProviderId,
	pub api_key: ProviderApiKey,
	pub updated_at: DateTime<Utc>,
}

impl TryFrom<&rusqlite::Row<'_>> for ProviderKeyRecord {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(ProviderKeyRecord {
			user_id: row_uuid(row, "user_id")?.into(),
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			api_key: ProviderApiKey::new(row.get("api_key")?),
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

/// Normalised provider id (`"openrouter"`-style): trimmed, lowercased,
/// non-empty, bounded. Construction is the validation.
newtype!(
	/// Normalized provider id, e.g. `"openrouter"`.
	ProviderId(String),
	derive(Eq, Serialize)
);

impl ProviderId {
	pub fn try_new(s: &str) -> Result<Self> {
		let id = s.trim().to_lowercase();
		if id.is_empty() {
			return Err(Error::Chat("provider id must not be empty".to_string()));
		}
		if id.chars().count() > PROVIDER_ID_MAX_CHARS {
			return Err(Error::Chat(format!(
				"provider id must not exceed {PROVIDER_ID_MAX_CHARS} characters"
			)));
		}
		Ok(Self(id))
	}
}

impl ProviderId {
	/// True when the provider hands out exact per-request USD, so any cost
	/// stored for it is reported. Every other provider's cost is computed
	/// locally and is an estimate by nature.
	pub fn reports_cost(&self) -> bool {
		matches!(self.as_str(), "openrouter" | "runware")
	}
}

impl std::str::FromStr for ProviderId {
	type Err = Error;

	fn from_str(s: &str) -> Result<Self> {
		Self::try_new(s)
	}
}

impl<'de> Deserialize<'de> for ProviderId {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ProviderId::try_new(&s).map_err(serde::de::Error::custom)
	}
}

/// How hard the model should reason (`reasoning.effort` on the wire).
/// `None` anywhere up the stack means the provider's default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
	Minimal,
	Low,
	Medium,
	High,
	Xhigh,
	Max,
}

impl Effort {
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Minimal => "minimal",
			Self::Low => "low",
			Self::Medium => "medium",
			Self::High => "high",
			Self::Xhigh => "xhigh",
			Self::Max => "max",
		}
	}
}

impl std::str::FromStr for Effort {
	type Err = Error;

	fn from_str(s: &str) -> Result<Self> {
		match s {
			"minimal" => Ok(Self::Minimal),
			"low" => Ok(Self::Low),
			"medium" => Ok(Self::Medium),
			"high" => Ok(Self::High),
			"xhigh" => Ok(Self::Xhigh),
			"max" => Ok(Self::Max),
			other => Err(Error::Chat(format!("invalid effort level: {other}"))),
		}
	}
}
