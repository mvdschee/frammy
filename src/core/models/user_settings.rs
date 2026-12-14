//! User settings: the per-user settings document.

use crate::{
	Error, Result,
	core::models::{
		auth::{UserId, row_uuid},
		settings::DefaultModel,
	},
};
use serde::{Deserialize, Serialize};

/// The per-user settings document: one JSON blob in `user_kv` (key
/// "settings"), the account's own choices, followed to every device. New
/// settings are added as a field with `#[serde(default)]`; neither storage
/// nor migrations change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UserSettings {
	/// The user's own model pick; None = the instance default applies.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub default_model: Option<DefaultModel>,
	/// The admin dismissed the welcome form on this account ("skip for
	/// now"), remembered across devices.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub welcome_dismissed: bool,
	/// The user's global system instruction, injected into every chat's
	/// system prompt. None or blank = the workspace base prompt alone.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub system_instruction: Option<String>,
	/// The user's preferred interface language (an ISO 639-1 code such as
	/// "en" or "nl"), followed to every device. None = the browser
	/// language applies.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub language: Option<String>,
}

impl UserSettings {
	pub fn is_empty(&self) -> bool {
		self.default_model.is_none()
			&& !self.welcome_dismissed
			&& self.system_instruction.as_deref().is_none_or(|s| s.trim().is_empty())
			&& self.language.as_deref().is_none_or(|s| s.trim().is_empty())
	}
}

/// One `user_kv` row: a scalar per-user choice.
#[derive(Debug, Clone)]
pub struct UserSettingRecord {
	pub user_id: UserId,
	pub key: String,
	pub value: String,
}

impl TryFrom<&rusqlite::Row<'_>> for UserSettingRecord {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(UserSettingRecord {
			user_id: row_uuid(row, "user_id")?.into(),
			key: row.get("key")?,
			value: row.get("value")?,
		})
	}
}
