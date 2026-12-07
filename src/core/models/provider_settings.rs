use crate::{Error, Result, core::models::providers::ProviderId, newtype};
use serde::{Deserialize, Serialize};

/// One allowed model id for a provider: trimmed, non-empty. Construction is
/// the validation.
newtype!(
	/// A model id the provider offers, e.g. `"openai/gpt-4o-mini"`.
	AllowedModel(String),
	derive(Serialize)
);

impl AllowedModel {
	pub fn try_new(s: &str) -> Result<Self> {
		let id = s.trim().to_string();
		if id.is_empty() {
			return Err(Error::Chat("model id must not be empty".to_string()));
		}
		Ok(Self(id))
	}
}

impl std::str::FromStr for AllowedModel {
	type Err = Error;

	fn from_str(s: &str) -> Result<Self> {
		Self::try_new(s)
	}
}

impl<'de> Deserialize<'de> for AllowedModel {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		AllowedModel::try_new(&s).map_err(serde::de::Error::custom)
	}
}

/// Whether the provider is on for the user. Construction is the validation.
newtype!(
	Enabled(bool),
	derive(Serialize, Deserialize)
);

/// Request the provider not retain or train on our data. Default on.
newtype!(
	ZeroRetention(bool),
	derive(Serialize, Deserialize)
);

/// The user's configuration for one provider: on/off, zero-retention
/// preference, the models they allow and the compacting model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSettings {
	pub provider: ProviderId,
	pub enabled: Enabled,
	/// Request the provider not retain or train on our data. Default on.
	pub zero_retention: ZeroRetention,
	pub models: Vec<AllowedModel>,
	/// Compacts long conversations and generates titles via this provider.
	/// None = the conversation's own model is used.
	pub compaction_model: Option<AllowedModel>,
}

/// One `provider_settings` row (without the allowed-models list).
#[derive(Debug, Clone)]
pub struct ProviderSettingsRecord {
	pub provider: ProviderId,
	pub enabled: Enabled,
	pub zero_retention: ZeroRetention,
	pub compaction_model: Option<AllowedModel>,
}

impl TryFrom<&rusqlite::Row<'_>> for ProviderSettingsRecord {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(ProviderSettingsRecord {
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			enabled: Enabled(row.get::<_, i64>("enabled")? != 0),
			zero_retention: ZeroRetention(row.get::<_, i64>("zero_retention")? != 0),
			compaction_model: row
				.get::<_, Option<String>>("compaction_model")?
				.map(|s| AllowedModel::try_new(&s))
				.transpose()?,
		})
	}
}

/// One `allowed_models` row.
#[derive(Debug, Clone)]
pub struct AllowedModelRecord {
	pub provider: ProviderId,
	pub model: AllowedModel,
}

impl TryFrom<&rusqlite::Row<'_>> for AllowedModelRecord {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(AllowedModelRecord {
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
		})
	}
}

/// One `instance_settings` row: a scalar per-user choice.
#[derive(Debug, Clone)]
pub struct InstanceSettingRecord {
	pub key: String,
	pub value: String,
}

impl TryFrom<&rusqlite::Row<'_>> for InstanceSettingRecord {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(InstanceSettingRecord {
			key: row.get("key")?,
			value: row.get("value")?,
		})
	}
}

/// One `model_verifications` row: the outcome of the admin's minimal test
/// request for an allowed model. `status` is `ok`, `zdr` (no zero-retention
/// endpoints) or `error`; `detail` carries the provider message on failure.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ModelVerification {
	pub provider: ProviderId,
	pub model: AllowedModel,
	pub status: String,
	pub detail: Option<String>,
	pub verified_at: String,
}

impl TryFrom<&rusqlite::Row<'_>> for ModelVerification {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(ModelVerification {
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
			status: row.get("status")?,
			detail: row.get("detail")?,
			verified_at: row.get("verified_at")?,
		})
	}
}

/// The whole per-user provider configuration, as stored and sent over the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceSettings {
	pub providers: Vec<ProviderSettings>,
}
