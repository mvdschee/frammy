use crate::{
	Error, Result,
	core::models::provider_settings::{AllowedModel, ProviderSettings},
	core::models::providers::ProviderId,
	newtype,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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

/// The scalar part of the instance settings document, stored as one JSON
/// blob (the `settings` key in `instance_kv`). New settings are added as a
/// field with `#[serde(default)]`; neither storage nor migrations change.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstanceSettings {
	/// Default model for new conversations. None = none chosen yet.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub default_model: Option<DefaultModel>,
	/// Per-provider default model for new conversations.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub model_defaults: BTreeMap<String, AllowedModel>,
}

impl InstanceSettings {
	pub fn is_empty(&self) -> bool {
		self.default_model.is_none() && self.model_defaults.is_empty()
	}
}

/// The whole instance settings document: the wire shape of
/// GET/PUT /api/v1/settings. Providers are stored in normalized tables; the
/// scalar part is one JSON blob, so the document grows without schema work.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
	pub providers: Vec<ProviderSettings>,
	#[serde(flatten)]
	pub instance: InstanceSettings,
}
