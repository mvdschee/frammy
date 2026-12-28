//! Settings: the instance settings and user settings types.

use crate::{
	Error, Result,
	core::models::providers::keys::{Effort, ProviderId},
	newtype,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Validated cap for one model id: stops one settings field from holding an
/// unbounded provider/model string.
pub const MODEL_ID_MAX_CHARS: usize = 200;
/// Most provider entries one instance settings document may carry.
pub const MAX_PROVIDERS: usize = 16;
/// Most allowed models (and context-window entries) per provider entry.
pub const MAX_MODELS_PER_PROVIDER: usize = 500;
/// Most models one admin verification request may probe in a single batch.
pub const MAX_VERIFY_MODELS: usize = 100;

/// One allowed model id for a provider: trimmed, non-empty, bounded.
/// Construction is the validation.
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
		if id.chars().count() > MODEL_ID_MAX_CHARS {
			return Err(Error::Chat(format!(
				"model id must not exceed {MODEL_ID_MAX_CHARS} characters"
			)));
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

/// The provider configuration for one provider: on/off, zero-retention
/// preference, the models it allows, the compacting model and the
/// pre-selected default model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSettings {
	pub provider: ProviderId,
	pub enabled: Enabled,
	/// Request the provider not retain or train on our data. Default on.
	pub zero_retention: ZeroRetention,
	#[serde(default)]
	pub models: AllowedModels,
	/// Context windows per selected model, filled from the live listing by
	/// the admin picker or by hand for providers that don't publish one
	/// (local). Compaction reads this before asking the provider.
	#[serde(default, skip_serializing_if = "ContextWindows::is_empty")]
	pub context_windows: ContextWindows,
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

/// Allowed models for one provider, capped. Deserialization runs the cap so
/// an oversized wire array cannot construct this type.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AllowedModels(Vec<AllowedModel>);

impl AllowedModels {
	pub fn try_new(models: Vec<AllowedModel>) -> Result<Self> {
		if models.len() > MAX_MODELS_PER_PROVIDER {
			return Err(Error::Chat(format!(
				"a provider may allow at most {MAX_MODELS_PER_PROVIDER} models"
			)));
		}
		Ok(Self(models))
	}

	pub fn as_slice(&self) -> &[AllowedModel] {
		&self.0
	}
}

impl std::ops::Deref for AllowedModels {
	type Target = Vec<AllowedModel>;

	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

impl<'de> Deserialize<'de> for AllowedModels {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let models = Vec::<AllowedModel>::deserialize(deserializer)?;
		AllowedModels::try_new(models).map_err(serde::de::Error::custom)
	}
}

/// Per-model context windows for one provider, capped.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ContextWindows(BTreeMap<AllowedModel, ContextWindow>);

impl ContextWindows {
	pub fn try_new(windows: BTreeMap<AllowedModel, ContextWindow>) -> Result<Self> {
		if windows.len() > MAX_MODELS_PER_PROVIDER {
			return Err(Error::Chat(format!(
				"a provider may map at most {MAX_MODELS_PER_PROVIDER} context windows"
			)));
		}
		Ok(Self(windows))
	}

	pub fn is_empty(&self) -> bool {
		self.0.is_empty()
	}
}

impl std::ops::Deref for ContextWindows {
	type Target = BTreeMap<AllowedModel, ContextWindow>;

	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

impl<'de> Deserialize<'de> for ContextWindows {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let windows = BTreeMap::<AllowedModel, ContextWindow>::deserialize(deserializer)?;
		ContextWindows::try_new(windows).map_err(serde::de::Error::custom)
	}
}

/// The instance's provider entries, capped.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ProviderSettingsList(Vec<ProviderSettings>);

impl ProviderSettingsList {
	pub fn try_new(providers: Vec<ProviderSettings>) -> Result<Self> {
		if providers.len() > MAX_PROVIDERS {
			return Err(Error::Chat(format!(
				"instance settings may configure at most {MAX_PROVIDERS} providers"
			)));
		}
		Ok(Self(providers))
	}
}

impl std::ops::Deref for ProviderSettingsList {
	type Target = Vec<ProviderSettings>;

	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

impl IntoIterator for ProviderSettingsList {
	type Item = ProviderSettings;
	type IntoIter = std::vec::IntoIter<ProviderSettings>;

	fn into_iter(self) -> Self::IntoIter {
		self.0.into_iter()
	}
}

impl<'de> Deserialize<'de> for ProviderSettingsList {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let providers = Vec::<ProviderSettings>::deserialize(deserializer)?;
		ProviderSettingsList::try_new(providers).map_err(serde::de::Error::custom)
	}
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
	pub providers: ProviderSettingsList,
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
/// Deserialization enforces the per-request model cap; the fields are private
/// so every constructor goes through [`VerifyModelsPayload::try_new`].
#[derive(Debug)]
pub struct VerifyModelsPayload {
	models: Vec<AllowedModel>,
}

impl VerifyModelsPayload {
	pub fn try_new(models: Vec<AllowedModel>) -> Result<Self> {
		if models.len() > MAX_VERIFY_MODELS {
			return Err(Error::Chat(format!(
				"at most {MAX_VERIFY_MODELS} models may be verified per request"
			)));
		}
		Ok(Self {
			models,
		})
	}

	pub fn models(&self) -> &[AllowedModel] {
		&self.models
	}

	pub fn into_models(self) -> Vec<AllowedModel> {
		self.models
	}
}

impl<'de> Deserialize<'de> for VerifyModelsPayload {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		#[derive(Deserialize)]
		struct Raw {
			models: Vec<AllowedModel>,
		}
		let raw = Raw::deserialize(deserializer)?;
		Self::try_new(raw.models).map_err(serde::de::Error::custom)
	}
}

#[cfg(test)]
#[path = "settings.test.rs"]
mod tests;
