use crate::{
	Error, Result,
	core::models::{auth::UserId, settings::DefaultModel},
	newtype,
	repository::row::row_uuid,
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

/// Whether background compaction may summarize this account's idle
/// conversations. Distinct from every other bool: a swap does not compile.
/// Default off (bool's `Default`) — sending conversations to the compaction
/// model is opt-in.
newtype!(BackgroundCompaction(bool), derive(Serialize, Deserialize, Copy, Default));

impl BackgroundCompaction {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn on(self) -> bool {
		self.0
	}

	/// `skip_serializing_if` target: an off toggle is the default and is not
	/// stored.
	pub fn is_default(value: &Self) -> bool {
		!value.0
	}
}

/// Whether the background tasks (compaction, chat titles, instruction
/// gathering) run on the local provider's model. Distinct from every other
/// bool: a swap does not compile. Default off (bool's `Default`) — opting
/// the account's task runs onto the local model is the user's choice.
/// Stored as `local_compaction` before the rename; the alias keeps those
/// blobs reading.
newtype!(LocalTasks(bool), derive(Serialize, Deserialize, Copy, Default));

impl LocalTasks {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn on(self) -> bool {
		self.0
	}

	/// `skip_serializing_if` target: an off toggle is the default and is not
	/// stored.
	pub fn is_default(value: &Self) -> bool {
		!value.0
	}
}

/// Whether background memory extraction may read this account's new chat
/// messages into the memory files. Distinct from every other bool: a swap
/// does not compile. Default off (bool's `Default`) — extracting memories
/// sends conversation content to the task model, so it is opt-in.
newtype!(BackgroundMemories(bool), derive(Serialize, Deserialize, Copy, Default));

impl BackgroundMemories {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn on(self) -> bool {
		self.0
	}

	/// `skip_serializing_if` target: an off toggle is the default and is not
	/// stored.
	pub fn is_default(value: &Self) -> bool {
		!value.0
	}
}

/// The admin dismissed the welcome form on this account ("skip for now"),
/// remembered across devices. Distinct from every other bool: a swap does not
/// compile. Default off (bool's `Default`) — the prompt only shows while this
/// is an explicit non-dismissed.
newtype!(WelcomeDismissed(bool), derive(Serialize, Deserialize, Copy, Default));

impl WelcomeDismissed {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn value(self) -> bool {
		self.0
	}

	/// `skip_serializing_if` target: an undismissed prompt is the default and
	/// is not stored.
	pub fn is_default(value: &Self) -> bool {
		!value.0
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
	#[serde(default, skip_serializing_if = "WelcomeDismissed::is_default")]
	pub welcome_dismissed: WelcomeDismissed,
	/// The user's global system instruction, injected into every chat's
	/// system prompt. None or blank = the workspace base prompt alone.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub system_instruction: Option<SystemInstruction>,
	/// The user's preferred interface language (an ISO 639-1 code such as
	/// "en" or "nl"), followed to every device. None = the browser
	/// language applies.
	#[serde(default, with = "language_opt", skip_serializing_if = "Option::is_none")]
	pub language: Option<Language>,
	/// Allow automatic background compacting: idle conversations over the
	/// soft cap are summarized by the compaction model. Default off —
	/// opt-in, because summarization sends conversation content to the
	/// compaction model.
	#[serde(default, skip_serializing_if = "BackgroundCompaction::is_default")]
	pub background_compaction: BackgroundCompaction,
	/// Run the background tasks (compaction, chat titles, instruction
	/// gathering) on the local provider's model instead of a paid one.
	/// Default off — opt-in, and it requires the admin to have picked a task
	/// model for the local provider.
	#[serde(default, alias = "local_compaction", skip_serializing_if = "LocalTasks::is_default")]
	pub local_tasks: LocalTasks,
	/// Allow automatic background memory extraction: the task model reads the
	/// account's new messages once a day (every few days on a paid provider)
	/// and updates the memory files, skipping anything sensitive, very
	/// private, or not useful later. Default off — opt-in, like background
	/// compaction.
	#[serde(default, skip_serializing_if = "BackgroundMemories::is_default")]
	pub background_memories: BackgroundMemories,
}

impl UserSettings {
	pub fn is_empty(&self) -> bool {
		self.default_model.is_none()
			&& !self.welcome_dismissed.value()
			&& self.system_instruction.as_ref().is_none_or(|s| s.0.trim().is_empty())
			&& self.language.is_none()
			&& !self.background_compaction.on()
			&& !self.local_tasks.on()
			&& !self.background_memories.on()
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
