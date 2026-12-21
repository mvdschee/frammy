//! Settings: the instance settings and user settings types.

use crate::{
	Error, Result,
	core::models::providers::keys::{Effort, ProviderId},
	newtype,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One allowed model id for a provider: trimmed, non-empty. Construction is
/// the validation.
newtype!(
	/// A model id the provider offers, e.g. `"openai/gpt-4o-mini"`.
	AllowedModel(String),
	derive(Serialize, Eq, PartialOrd, Ord)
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

/// A model's context window in tokens. Non-zero: a window of zero cannot
/// run a turn and must not silence budget checks by accident.
newtype!(ContextWindow(u64), derive(Serialize, Copy, Eq, PartialOrd, Ord));

impl ContextWindow {
	pub fn try_new(value: u64) -> Result<Self> {
		if value == 0 {
			return Err(Error::Chat("context window must be greater than zero".to_string()));
		}
		Ok(Self(value))
	}

	pub const fn value(self) -> u64 {
		self.0
	}
}

impl<'de> Deserialize<'de> for ContextWindow {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let value = u64::deserialize(deserializer)?;
		ContextWindow::try_new(value).map_err(serde::de::Error::custom)
	}
}

/// Whether the provider is on for this instance. Construction is the validation.
newtype!(Enabled(bool), derive(Serialize, Deserialize));

/// Request the provider not retain or train on our data. Default on.
/// Distinct from `Enabled` and every other bool: a swap does not compile.
newtype!(ZeroRetention(bool), derive(Serialize, Deserialize, Copy));

impl ZeroRetention {
	/// The instance's stored preference, or the default (`true`) when the
	/// provider is unconfigured.
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn value(self) -> bool {
		self.0
	}
}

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
	/// Context windows per selected model, filled from the live listing by
	/// the admin picker or by hand for providers that don't publish one
	/// (local). Compaction reads this before asking the provider.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub context_windows: BTreeMap<AllowedModel, ContextWindow>,
	/// Runs this provider's background tasks: compacting long conversations,
	/// chat titles and instruction gathering. None = the conversation's own
	/// model is used. Stored as `compaction_model` before the rename; the
	/// alias keeps those blobs reading.
	#[serde(default, alias = "compaction_model")]
	pub task_model: Option<AllowedModel>,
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

/// The model settings new conversations start on: the admin's instance
/// default (chosen in the welcome flow or the admin settings) or a user's
/// own pick, stored in their account settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefaultModel {
	pub provider: ProviderId,
	pub model: AllowedModel,
	/// Reasoning effort, or None ("", null) = the provider's default.
	#[serde(default, with = "effort_opt")]
	pub effort: Option<Effort>,
}

/// `Option<Effort>` as the effort string, `"null"` or the empty string (the
/// clients' "provider's default") for `None`.
mod effort_opt {
	use crate::core::models::providers::keys::Effort;
	use serde::{Deserialize, Deserializer, Serializer};

	pub fn serialize<S: Serializer>(
		value: &Option<Effort>,
		serializer: S,
	) -> Result<S::Ok, S::Error> {
		match value {
			Some(effort) => serializer.serialize_some(effort.as_str()),
			None => serializer.serialize_none(),
		}
	}

	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<Option<Effort>, D::Error> {
		let s: Option<String> = Option::deserialize(deserializer)?;
		match s.as_deref() {
			None | Some("") => Ok(None),
			Some(other) => other.parse::<Effort>().map(Some).map_err(serde::de::Error::custom),
		}
	}
}

/// The whole instance settings document: the wire shape of GET/PUT
/// /api/v1/settings and one JSON blob in `instance_kv` (the `settings` key).
/// New settings are added as a field with `#[serde(default)]`; neither
/// storage nor migrations change.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstanceSettings {
	/// The provider configuration: on/off, zero-retention preference,
	/// allowed models, task model and pre-selected default, per provider.
	#[serde(default)]
	pub providers: Vec<ProviderSettings>,
	/// Default model for new conversations. None = none chosen yet.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub default_model: Option<DefaultModel>,
	/// Web search: on/off and which search provider serves it. None = off;
	/// each user supplies their own key for the provider in their settings.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub web_search: Option<WebSearchSettings>,
}

impl InstanceSettings {
	pub fn is_empty(&self) -> bool {
		self.providers.is_empty() && self.default_model.is_none() && self.web_search.is_none()
	}
}

/// The web search configuration: which search provider serves the
/// `web_search`/`web_fetch` chat tools and whether the admin has turned
/// web search on. The provider id is one of the registered search
/// providers (`"tavily"` today); the save path checks membership.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchSettings {
	pub provider: ProviderId,
	pub enabled: Enabled,
}

/// Raw request shape for admin model verification: the models to probe.
#[derive(Debug, Deserialize)]
pub struct VerifyModelsPayload {
	pub models: Vec<AllowedModel>,
}
