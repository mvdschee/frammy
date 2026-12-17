use crate::{
	Error, Result,
	core::models::{
		auth::{UserId, row_uuid},
		settings::DefaultModel,
	},
	newtype,
};
use serde::{Deserialize, Serialize};

/// The languages the interface ships with. The set is static: adding a
/// language means writing the translations (frontend/src/i18n/lang/*.json)
/// and extending this list.
const SUPPORTED_LANGUAGES: &[&str] = &["en", "id", "nl"];

/// Upper bound for the stored system instruction: it is injected into every
/// chat's system prompt, so one account cannot flood its own context.
pub const INSTRUCTION_MAX_CHARS: usize = 8000;

newtype!(
	/// The user's interface language: one of `SUPPORTED_LANGUAGES`.
	/// Construction is the validation — an unsupported code cannot exist.
	Language(String),
	derive(Serialize)
);

impl Language {
	pub fn try_new(raw: &str) -> Result<Self> {
		let language = raw.trim();
		if !SUPPORTED_LANGUAGES.contains(&language) {
			return Err(Error::Chat(format!("language '{language}' is not supported")));
		}
		Ok(Self(language.to_string()))
	}
}

impl<'de> Deserialize<'de> for Language {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		Language::try_new(&s).map_err(serde::de::Error::custom)
	}
}

/// `Option<Language>` from the settings document: absent or `""` = the
/// browser language applies.
mod language_opt {
	use super::Language;
	use serde::{Deserialize, Deserializer, Serializer};

	pub fn serialize<S: Serializer>(
		value: &Option<Language>,
		serializer: S,
	) -> Result<S::Ok, S::Error> {
		match value {
			Some(language) => serializer.serialize_some(language.as_str()),
			None => serializer.serialize_none(),
		}
	}

	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<Option<Language>, D::Error> {
		match Option::<String>::deserialize(deserializer)? {
			None => Ok(None),
			Some(s) if s.trim().is_empty() => Ok(None),
			Some(s) => Language::try_new(&s).map(Some).map_err(serde::de::Error::custom),
		}
	}
}

newtype!(
	/// The user's global system instruction, injected into every chat's
	/// system prompt. Trimmed; bounded by `INSTRUCTION_MAX_CHARS`.
	/// Construction is the validation.
	SystemInstruction(String),
	derive(Serialize)
);

impl SystemInstruction {
	pub fn try_new(raw: &str) -> Result<Self> {
		let instruction = raw.trim();
		if instruction.chars().count() > INSTRUCTION_MAX_CHARS {
			return Err(Error::Chat(format!(
				"instruction must not exceed {INSTRUCTION_MAX_CHARS} characters"
			)));
		}
		Ok(Self(instruction.to_string()))
	}
}

impl<'de> Deserialize<'de> for SystemInstruction {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		SystemInstruction::try_new(&s).map_err(serde::de::Error::custom)
	}
}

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
	pub system_instruction: Option<SystemInstruction>,
	/// The user's preferred interface language (an ISO 639-1 code such as
	/// "en" or "nl"), followed to every device. None = the browser
	/// language applies.
	#[serde(default, with = "language_opt", skip_serializing_if = "Option::is_none")]
	pub language: Option<Language>,
}

impl UserSettings {
	pub fn is_empty(&self) -> bool {
		self.default_model.is_none()
			&& !self.welcome_dismissed
			&& self.system_instruction.as_ref().is_none_or(|s| s.0.trim().is_empty())
			&& self.language.is_none()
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
