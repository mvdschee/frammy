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

/// Whether the provider is on for this instance. Construction is the validation.
newtype!(Enabled(bool), derive(Serialize, Deserialize));

/// Request the provider not retain or train on our data. Default on.
newtype!(ZeroRetention(bool), derive(Serialize, Deserialize));

/// The instance configuration for one provider: on/off, zero-retention
/// preference, the models it allows, the compacting model and the
/// pre-selected default model.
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
	/// The model pre-selected in the picker for this provider. Also the
	/// fallback when the instance has no default model: the first provider
	/// with a pre-selection wins.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub default_model: Option<AllowedModel>,
}

/// One `instance_kv` row: a scalar instance-wide choice.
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

/// Reasoning effort sent with every request: "" (the provider's default) or
/// one of the known levels. Construction is the validation.
newtype!(
	/// A reasoning effort level, e.g. `"medium"`; empty means the provider's default.
	Effort(String),
	derive(Serialize)
);

impl Effort {
	pub fn try_new(s: &str) -> Result<Self> {
		let effort = s.trim().to_string();
		match effort.as_str() {
			"" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" => Ok(Self(effort)),
			other => Err(Error::Config(format!("unknown reasoning effort: {other}"))),
		}
	}
}

impl std::str::FromStr for Effort {
	type Err = Error;

	fn from_str(s: &str) -> Result<Self> {
		Self::try_new(s)
	}
}

impl<'de> Deserialize<'de> for Effort {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		Effort::try_new(&s).map_err(serde::de::Error::custom)
	}
}

/// The model settings new conversations start on: the admin's instance
/// default (chosen in the welcome flow or the admin settings) or a user's
/// own pick, stored in their account settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefaultModel {
	pub provider: ProviderId,
	pub model: AllowedModel,
	pub effort: Effort,
}

/// The whole instance settings document: the wire shape of GET/PUT
/// /api/v1/settings and one JSON blob in `instance_kv` (the `settings` key).
/// New settings are added as a field with `#[serde(default)]`; neither
/// storage nor migrations change.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstanceSettings {
	/// The provider configuration: on/off, zero-retention preference,
	/// allowed models, compacting model and pre-selected default, per
	/// provider.
	#[serde(default)]
	pub providers: Vec<ProviderSettings>,
	/// Default model for new conversations. None = none chosen yet.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub default_model: Option<DefaultModel>,
}

impl InstanceSettings {
	pub fn is_empty(&self) -> bool {
		self.providers.is_empty() && self.default_model.is_none()
	}
}
