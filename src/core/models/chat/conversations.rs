//! Chat: the conversation, message, and attachment types.

use crate::{
	Error, Result,
	core::models::{
		TITLE_MAX_CHARS,
		artifact::artifacts::ArtifactId,
		auth::UserId,
		chat::groups::GroupId,
		filesystem::UploadFileName,
		project::projects::ProjectId,
		providers::keys::{Effort, ProviderId},
		settings::AllowedModel,
		usage::{CachedTokens, CompletionTokens, CostUsd, PromptTokens},
	},
	id_newtype, newtype,
	repository::row::{row_datetime, row_uuid, row_uuid_opt},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Most attachments one message may link. The composer mirrors this
/// client-side.
pub const MAX_ATTACHMENTS: usize = 4;

/// Longest user message text accepted in one send.
pub const MESSAGE_MAX_CHARS: usize = 64_000;

/// Most conversation ids one bulk delete/restore request may carry.
pub const MAX_BULK_CONVERSATIONS: usize = 500;

// --- IDs ---
// Distinct newtypes over Uuid (see `id_newtype!`): the compiler rejects an id
// used where a different id kind is expected. They deref to Uuid and
// serialize as their string.

id_newtype!(
	/// One conversation's id.
	ConversationId
);

id_newtype!(
	/// One message's row id.
	ChatMessageId
);

id_newtype!(
	/// One attachment's id; also the base of the stored file's name under the
	/// conversation's workspace attachments dir.
	///
	/// # Pending vs sent
	///
	/// An attachment id alone does not carry a "pending" or "sent" distinction.
	/// That distinction is enforced by the SQL layer: only sent messages have rows
	/// in the `message_attachments` table, so a pending upload (one that exists on
	/// disk but has not been linked to a message yet) will never be served by
	/// `load_attachment`, which joins through the message table.
	AttachmentId
);

/// The image types the model accepts as inline image parts and the upload
/// pipeline can produce or pass through. Byte-sniffing lives in
/// `services/image_processing`; this enum is the image-specific stored form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaType {
	Jpeg,
	Png,
	Gif,
	Webp,
	Bmp,
	Tiff,
}

impl MediaType {
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Jpeg => "image/jpeg",
			Self::Png => "image/png",
			Self::Gif => "image/gif",
			Self::Webp => "image/webp",
			Self::Bmp => "image/bmp",
			Self::Tiff => "image/tiff",
		}
	}

	/// Parses the stored `media_type` column text (the `as_str` form).
	pub fn parse(s: &str) -> Option<Self> {
		match s {
			"image/jpeg" => Some(Self::Jpeg),
			"image/png" => Some(Self::Png),
			"image/gif" => Some(Self::Gif),
			"image/webp" => Some(Self::Webp),
			"image/bmp" => Some(Self::Bmp),
			"image/tiff" => Some(Self::Tiff),
			_ => None,
		}
	}
}

// --- Title ---

newtype!(
	/// A conversation title: trimmed, non-empty, bounded. Construction is the
	/// validation — user renames and generated titles both go through
	/// `try_new`.
	Title(String),
	derive(Serialize)
);

impl Title {
	pub fn try_new(raw: &str) -> Result<Self> {
		let title = raw.trim();
		if title.is_empty() {
			return Err(Error::Chat("title must not be empty".to_string()));
		}
		if title.chars().count() > TITLE_MAX_CHARS {
			return Err(Error::Chat(format!("title must not exceed {TITLE_MAX_CHARS} characters")));
		}
		Ok(Self(title.to_string()))
	}
}

impl<'de> Deserialize<'de> for Title {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		Title::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- Tool call id ---

newtype!(
	/// The provider's id for one tool call, round-tripped through the stored
	/// `tool` message. Distinct from message content: a swap does not compile.
	ToolCallId(String),
	derive(Serialize, Eq)
);

impl ToolCallId {
	pub fn try_new(id: &str) -> Result<Self> {
		if id.trim().is_empty() {
			return Err(Error::Chat("tool call id must not be empty".to_string()));
		}
		Ok(Self(id.to_string()))
	}
}

impl<'de> Deserialize<'de> for ToolCallId {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let s = String::deserialize(deserializer)?;
		ToolCallId::try_new(&s).map_err(serde::de::Error::custom)
	}
}

// --- Isolation flag ---

newtype!(
	/// Isolated mode of a conversation. A `bool` in its own type, so a flag
	/// never slips into or out of a plain boolean at a call site.
	Private(bool),
	derive(Serialize, Deserialize, Copy, Eq, Hash)
);

impl Private {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn value(self) -> bool {
		self.0
	}
}

// --- Byte counts ---

newtype!(
	/// A stored byte count (an attachment's size). Distinct from token counts
	/// and every other number: a swap does not compile.
	StoredBytes(u64),
	derive(Serialize, Deserialize, Copy, Eq, Hash)
);

impl StoredBytes {
	pub const fn new(value: u64) -> Self {
		Self(value)
	}

	pub const fn value(self) -> u64 {
		self.0
	}
}

/// Largest single image inlined into a model request (raw bytes).
pub const INLINE_IMAGE_MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Aggregate raw image bytes inlined into one message or one live tool run.
pub const INLINE_IMAGE_TOTAL_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// One validated image a tool hands to the model: raw bytes within the
/// per-image inline budget plus the note persisted when the image is not
/// replayed. Construction is the validation — tools cannot emit raw image
/// bytes around this type.
#[derive(Debug, Clone)]
pub struct ToolImage {
	media_type: MediaType,
	data: Vec<u8>,
	note: String,
}

impl ToolImage {
	pub fn try_new(media_type: MediaType, data: Vec<u8>, note: String) -> Result<Self> {
		if data.len() as u64 > INLINE_IMAGE_MAX_BYTES {
			return Err(Error::Chat(format!(
				"image is {} bytes, over the {INLINE_IMAGE_MAX_BYTES}-byte image limit",
				data.len()
			)));
		}
		if note.trim().is_empty() {
			return Err(Error::Chat("tool image note must not be empty".to_string()));
		}
		Ok(Self {
			media_type,
			data,
			note,
		})
	}

	pub fn media_type(&self) -> MediaType {
		self.media_type
	}

	pub fn data(&self) -> &[u8] {
		&self.data
	}

	pub fn note(&self) -> &str {
		&self.note
	}
}

// --- Serving media types ---

/// Media type for a stored attachment or shared file: the image types the
/// sniffer detects, plus the extension-based fallbacks, plus the generic
/// default. The serve-route inline/attachment decision lives on the type;
/// non-image attachments are stored and served as files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeMediaType {
	Jpeg,
	Png,
	Gif,
	Webp,
	Bmp,
	Tiff,
	Text,
	Pdf,
	Zip,
	Svg,
	Audio,
	Video,
	OctetStream,
}

impl ServeMediaType {
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Jpeg => "image/jpeg",
			Self::Png => "image/png",
			Self::Gif => "image/gif",
			Self::Webp => "image/webp",
			Self::Bmp => "image/bmp",
			Self::Tiff => "image/tiff",
			Self::Text => "text/plain",
			Self::Pdf => "application/pdf",
			Self::Zip => "application/zip",
			Self::Svg => "image/svg+xml",
			Self::Audio => "audio/mpeg",
			Self::Video => "video/mp4",
			Self::OctetStream => "application/octet-stream",
		}
	}

	/// The workspace-file route's disposition: images render inline, SVG
	/// downloads (browsers execute SVG on navigation), everything else
	/// downloads.
	pub fn inline_render(self) -> bool {
		matches!(self, Self::Jpeg | Self::Png | Self::Gif | Self::Webp | Self::Bmp | Self::Tiff)
	}

	/// The image media type for image parts the model can see; `None` for
	/// file attachments.
	pub fn image_type(self) -> Option<MediaType> {
		match self {
			Self::Jpeg => Some(MediaType::Jpeg),
			Self::Png => Some(MediaType::Png),
			Self::Gif => Some(MediaType::Gif),
			Self::Webp => Some(MediaType::Webp),
			Self::Bmp => Some(MediaType::Bmp),
			Self::Tiff => Some(MediaType::Tiff),
			_ => None,
		}
	}

	/// Canonical file-name extension for the stored attachment file.
	pub fn ext(self) -> &'static str {
		match self {
			Self::Jpeg => "jpg",
			Self::Png => "png",
			Self::Gif => "gif",
			Self::Webp => "webp",
			Self::Bmp => "bmp",
			Self::Tiff => "tiff",
			Self::Text => "txt",
			Self::Pdf => "pdf",
			Self::Zip => "zip",
			Self::Svg => "svg",
			Self::Audio => "mp3",
			Self::Video => "mp4",
			Self::OctetStream => "bin",
		}
	}

	/// Parses the stored `media_type` column text (the `as_str` form).
	pub fn parse(s: &str) -> Option<Self> {
		if let Some(image) = MediaType::parse(s) {
			return Some(Self::from(image));
		}
		match s {
			"text/plain" => Some(Self::Text),
			"application/pdf" => Some(Self::Pdf),
			"application/zip" => Some(Self::Zip),
			"image/svg+xml" => Some(Self::Svg),
			"audio/mpeg" => Some(Self::Audio),
			"video/mp4" => Some(Self::Video),
			"application/octet-stream" => Some(Self::OctetStream),
			_ => None,
		}
	}
}

impl Serialize for ServeMediaType {
	fn serialize<S: serde::Serializer>(
		&self,
		serializer: S,
	) -> std::result::Result<S::Ok, S::Error> {
		serializer.serialize_str(self.as_str())
	}
}

impl<'de> Deserialize<'de> for ServeMediaType {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		let raw = String::deserialize(deserializer)?;
		ServeMediaType::parse(&raw).ok_or_else(|| serde::de::Error::custom("unknown media type"))
	}
}

impl From<MediaType> for ServeMediaType {
	fn from(media: MediaType) -> Self {
		match media {
			MediaType::Jpeg => Self::Jpeg,
			MediaType::Png => Self::Png,
			MediaType::Gif => Self::Gif,
			MediaType::Webp => Self::Webp,
			MediaType::Bmp => Self::Bmp,
			MediaType::Tiff => Self::Tiff,
		}
	}
}

// --- Role ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
	System,
	User,
	Assistant,
	/// Result of a tool call from the previous assistant turn.
	Tool,
}

impl ChatRole {
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::System => "system",
			Self::User => "user",
			Self::Assistant => "assistant",
			Self::Tool => "tool",
		}
	}
}

impl std::str::FromStr for ChatRole {
	type Err = Error;

	fn from_str(s: &str) -> Result<Self> {
		match s {
			"system" => Ok(Self::System),
			"user" => Ok(Self::User),
			"assistant" => Ok(Self::Assistant),
			"tool" => Ok(Self::Tool),
			_ => Err(Error::Chat(format!("invalid message role: {s}"))),
		}
	}
}

// --- Domain structs ---

/// Where a conversation sits in the sidebar organization: unfiled, in a group
/// folder, or in a project. Groups and projects are mutually exclusive by
/// construction; the artifact link is independent and may coexist with either.
/// The wire shape is a tagged object: `{"kind":"unfiled"}`,
/// `{"kind":"group","id":"…"}` or `{"kind":"project","id":"…"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Container {
	Unfiled,
	Group(GroupId),
	Project(ProjectId),
}

impl Container {
	/// Construction is the validation: a chat cannot be in a group and a
	/// project at the same time.
	pub fn try_new(group_id: Option<GroupId>, project_id: Option<ProjectId>) -> Result<Self> {
		match (group_id, project_id) {
			(Some(_), Some(_)) => {
				Err(Error::Chat("a chat can be in a group or a project, not both".to_string()))
			},
			(Some(group_id), None) => Ok(Self::Group(group_id)),
			(None, Some(project_id)) => Ok(Self::Project(project_id)),
			(None, None) => Ok(Self::Unfiled),
		}
	}

	pub fn group(self) -> Option<GroupId> {
		match self {
			Self::Group(id) => Some(id),
			_ => None,
		}
	}

	pub fn project(self) -> Option<ProjectId> {
		match self {
			Self::Project(id) => Some(id),
			_ => None,
		}
	}
}

/// One conversation. `provider` + `model` are the per-conversation selection,
/// persisted so a reopen continues with the same model.
#[derive(Clone)]
pub struct Conversation {
	pub id: ConversationId,
	pub user_id: UserId,
	pub title: Option<Title>,
	pub provider: ProviderId,
	pub model: AllowedModel,
	/// Reasoning effort; `None` = the provider's default.
	pub effort: Option<Effort>,
	/// The artifact this chat works in; `None` = no artifact. Independent of
	/// the group/project container.
	pub artifact_id: Option<ArtifactId>,
	/// The group or project this chat is filed under; `Unfiled` = neither.
	pub container: Container,
	/// Isolated mode: nothing from this chat feeds the account memory (the
	/// memory job skips it, the save tool is refused inside) and other chats
	/// cannot search or read it. Everything else behaves normally.
	pub private: Private,
	pub created_at: DateTime<Utc>,
	pub updated_at: DateTime<Utc>,
}

/// The wire shape stays flat and backwards compatible: `artifact_id`,
/// `group_id` and `project_id`, derived from the container.
impl Serialize for Conversation {
	fn serialize<S: serde::Serializer>(
		&self,
		serializer: S,
	) -> std::result::Result<S::Ok, S::Error> {
		use serde::ser::SerializeStruct;
		let mut state = serializer.serialize_struct("Conversation", 12)?;
		state.serialize_field("id", &self.id)?;
		state.serialize_field("user_id", &self.user_id)?;
		state.serialize_field("title", &self.title)?;
		state.serialize_field("provider", &self.provider)?;
		state.serialize_field("model", &self.model)?;
		state.serialize_field("effort", &self.effort)?;
		state.serialize_field("artifact_id", &self.artifact_id)?;
		state.serialize_field("private", &self.private)?;
		state.serialize_field("group_id", &self.container.group())?;
		state.serialize_field("project_id", &self.container.project())?;
		state.serialize_field("created_at", &self.created_at)?;
		state.serialize_field("updated_at", &self.updated_at)?;
		state.end()
	}
}

/// One conversation in the trash, as the settings' "recently deleted"
/// section lists it. The deleted_at timestamp is when the undo window
/// started; the background purge removes the row a day later.
#[derive(Clone, Serialize)]
pub struct TrashedConversation {
	pub id: ConversationId,
	pub title: Option<Title>,
	pub artifact_id: Option<ArtifactId>,
	pub updated_at: DateTime<Utc>,
	pub deleted_at: DateTime<Utc>,
}

/// One stored message. `tool_calls_json` (assistant) and `tool_call_id` (tool)
/// carry the tool-call round-trip; see providers::ChatMessage for the
/// provider-facing shape. `reasoning` (assistant) keeps the thinking text
/// streamed before the reply, so the client can show it after the fact.
/// `attachments` is filled in by the query layer (handlers attach rows from
/// the message_attachments table); row decoding starts it empty.
#[derive(Clone, Serialize, Deserialize)]
pub struct Message {
	pub id: ChatMessageId,
	pub conversation_id: ConversationId,
	pub role: ChatRole,
	pub content: String,
	#[serde(default)]
	pub reasoning: String,
	pub tool_call_id: Option<ToolCallId>,
	pub tool_calls_json: Option<String>,
	pub created_at: DateTime<Utc>,
	/// Usage reported for this assistant round, frozen at save time. Null on
	/// non-assistant rows and on streams that carried no usage object.
	#[serde(default)]
	pub prompt_tokens: Option<PromptTokens>,
	#[serde(default)]
	pub completion_tokens: Option<CompletionTokens>,
	#[serde(default)]
	pub cached_tokens: Option<CachedTokens>,
	#[serde(default)]
	pub cost_usd: Option<CostUsd>,
	#[serde(default)]
	pub attachments: Vec<MessageAttachment>,
}

/// One file attached to a message. Its stored file lives at
/// `attachments/{file_name}` in the conversation workspace (the chat's
/// `/attachments` mount): `file_name` is the stored name chosen at upload
/// (the upload name, numbered on collision), and `size` is the stored byte
/// count. Images are shown inline and sent as image parts; other files keep
/// their name and are sent as text or metadata.
#[derive(Clone, Serialize, Deserialize)]
pub struct MessageAttachment {
	pub message_id: ChatMessageId,
	pub id: AttachmentId,
	pub user_id: UserId,
	pub conversation_id: ConversationId,
	pub file_name: Option<UploadFileName>,
	pub size: StoredBytes,
	pub media_type: ServeMediaType,
	pub created_at: DateTime<Utc>,
}

impl MessageAttachment {
	pub fn try_new(
		message_id: ChatMessageId,
		id: AttachmentId,
		user_id: UserId,
		conversation_id: ConversationId,
		file_name: Option<UploadFileName>,
		size: StoredBytes,
		media_type: ServeMediaType,
	) -> Result<Self> {
		Ok(Self {
			message_id,
			id,
			user_id,
			conversation_id,
			file_name,
			size,
			media_type,
			created_at: Utc::now(),
		})
	}
}

// --- Construction (validation lives here, not in handlers) ---

impl Conversation {
	/// `title` arrives validated (`Title`); `None` = untitled until the
	/// background title generation lands. `private` is the creation-time
	/// isolated-mode flag; it is never changed afterwards.
	#[allow(clippy::too_many_arguments)]
	pub fn try_new(
		user_id: UserId,
		title: Option<Title>,
		provider: ProviderId,
		model: AllowedModel,
		effort: Option<Effort>,
		artifact_id: Option<ArtifactId>,
		container: Container,
		private: Private,
	) -> Result<Self> {
		let now = Utc::now();

		Ok(Self {
			id: ConversationId::new(),
			user_id,
			title,
			provider,
			model,
			effort,
			artifact_id,
			container,
			private,
			created_at: now,
			updated_at: now,
		})
	}
}

impl Message {
	/// Plain text message (system/user/assistant without tool calls).
	pub fn try_new_text(
		conversation_id: ConversationId,
		role: ChatRole,
		content: String,
	) -> Result<Self> {
		Self::try_new(conversation_id, role, content, String::new(), None, None)
	}

	/// Assistant message with the reasoning (thinking) text that preceded it.
	pub fn try_new_assistant(
		conversation_id: ConversationId,
		content: String,
		reasoning: String,
	) -> Result<Self> {
		Self::try_new(conversation_id, ChatRole::Assistant, content, reasoning, None, None)
	}

	/// Assistant message that requests tool calls; `tool_calls_json` is the
	/// raw JSON array `[{id, name, arguments_json}]` as the model produced it.
	pub fn try_new_assistant_tool_calls(
		conversation_id: ConversationId,
		content: String,
		reasoning: String,
		tool_calls_json: String,
	) -> Result<Self> {
		Self::try_new(
			conversation_id,
			ChatRole::Assistant,
			content,
			reasoning,
			None,
			Some(tool_calls_json),
		)
	}

	/// Tool result message answering the call with `tool_call_id`.
	pub fn try_new_tool_response(
		conversation_id: ConversationId,
		tool_call_id: ToolCallId,
		content: String,
	) -> Result<Self> {
		Self::try_new(
			conversation_id,
			ChatRole::Tool,
			content,
			String::new(),
			Some(tool_call_id),
			None,
		)
	}

	fn try_new(
		conversation_id: ConversationId,
		role: ChatRole,
		content: String,
		reasoning: String,
		tool_call_id: Option<ToolCallId>,
		tool_calls_json: Option<String>,
	) -> Result<Self> {
		match role {
			ChatRole::Tool if tool_call_id.is_none() => {
				return Err(Error::Chat("tool message requires tool_call_id".to_string()));
			},
			ChatRole::Assistant if tool_calls_json.is_some() => {}, // tool-call round
			ChatRole::Assistant if !tool_call_id.is_none() => {
				return Err(Error::Chat("assistant message cannot have tool_call_id".to_string()));
			},
			ChatRole::Tool | ChatRole::Assistant => {}, // plain variant, checked above
			ChatRole::System | ChatRole::User => {
				if tool_call_id.is_some() || tool_calls_json.is_some() {
					return Err(Error::Chat(format!(
						"{} message cannot carry tool-call data",
						role.as_str()
					)));
				}
			},
		}

		Ok(Self {
			id: ChatMessageId::new(),
			conversation_id,
			role,
			content,
			reasoning,
			tool_call_id,
			tool_calls_json,
			created_at: Utc::now(),
			prompt_tokens: None,
			completion_tokens: None,
			cached_tokens: None,
			cost_usd: None,
			attachments: Vec::new(),
		})
	}
}

// --- Request payloads ---

#[derive(Debug, Clone, Deserialize)]
pub struct CreateConversationPayload {
	pub title: Option<Title>,
	pub provider: ProviderId,
	pub model: AllowedModel,
	/// Reasoning effort; absent or null = provider default.
	pub effort: Option<Effort>,
	/// The artifact this chat works in; absent or null = a plain chat. The
	/// handler validates that it exists, is live and belongs to the caller.
	pub artifact_id: Option<ArtifactId>,
	/// The group or project this chat is filed under; absent = unfiled. The
	/// handler validates ownership of the group or project.
	#[serde(default)]
	pub container: Option<Container>,
	/// Isolated mode; absent or false = a regular chat.
	#[serde(default)]
	pub private: Option<Private>,
}

/// Fields a PATCH may change. Private mode is deliberately absent: it is
/// chosen at creation and cannot be changed afterwards, so an existing chat
/// can never gain or lose it by accident.
#[derive(Debug, Clone, Deserialize)]
pub struct UpdateConversationPayload {
	/// Double option (parsed by `title_opt`): absent or null = leave
	/// unchanged, an empty string = clear, a value = set it (validated and
	/// capped by `Title`).
	#[serde(default, with = "title_opt")]
	pub title: Option<Option<Title>>,
	pub provider: Option<ProviderId>,
	pub model: Option<AllowedModel>,
	/// Double option (parsed by `effort_opt`): absent = leave unchanged,
	/// null (or "") = clear to provider default, a value = set it.
	#[serde(default, with = "effort_opt")]
	pub effort: Option<Option<Effort>>,
	/// Double option (parsed by `artifact_opt`): absent = leave unchanged,
	/// null (or "") = clear the artifact link, a value = point the chat at
	/// that artifact (validated owned and live by the handler).
	#[serde(default, with = "artifact_opt")]
	pub artifact_id: Option<Option<ArtifactId>>,
	/// The group or project slot. Absent = leave unchanged;
	/// `{"kind":"unfiled"}` = file it nowhere; a group/project value sets it
	/// (validated owned by the handler).
	#[serde(default)]
	pub container: Option<Container>,
}

/// `Option<Option<Title>>` from the PATCH body: serde alone conflates a JSON
/// `null` with an absent field, and the client clears the title by sending
/// an empty string.
mod title_opt {
	use super::Title;
	use serde::{Deserialize, Deserializer};

	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<Option<Option<Title>>, D::Error> {
		match Option::<String>::deserialize(deserializer)? {
			None => Ok(None),
			Some(s) if s.trim().is_empty() => Ok(Some(None)),
			Some(s) => Title::try_new(&s).map(|t| Some(Some(t))).map_err(serde::de::Error::custom),
		}
	}
}

/// `Option<Option<Effort>>` from the PATCH body: serde alone conflates a
/// JSON `null` with an absent field, and `null` is the client's "back to the
/// provider's default".
mod effort_opt {
	use crate::core::models::providers::keys::Effort;
	use serde::{Deserialize, Deserializer};

	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<Option<Option<Effort>>, D::Error> {
		match Option::<String>::deserialize(deserializer)? {
			None => Ok(None),
			Some(s) if s.trim().is_empty() => Ok(Some(None)),
			Some(s) => s.parse::<Effort>().map(|e| Some(Some(e))).map_err(serde::de::Error::custom),
		}
	}
}

/// `Option<Option<ArtifactId>>` from the PATCH body: serde alone conflates a
/// JSON `null` with an absent field, and `null` is how the client clears the
/// artifact link.
mod artifact_opt {
	use super::ArtifactId;
	use serde::{Deserialize, Deserializer};

	pub fn deserialize<'de, D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<Option<Option<ArtifactId>>, D::Error> {
		match Option::<String>::deserialize(deserializer)? {
			None => Ok(Some(None)),
			Some(s) if s.trim().is_empty() => Ok(Some(None)),
			Some(s) => {
				ArtifactId::parse(&s).map(|id| Some(Some(id))).map_err(serde::de::Error::custom)
			},
		}
	}
}

#[derive(Debug, Clone)]
pub struct SendMessagePayload {
	content: String,
	/// Uploaded files (by their upload id) riding along this message.
	attachments: Option<Vec<AttachmentInput>>,
}

impl SendMessagePayload {
	pub fn try_new(content: String, attachments: Option<Vec<AttachmentInput>>) -> Result<Self> {
		validate_send_message(&content, attachments.as_deref()).map_err(Error::Chat)?;
		Ok(Self {
			content,
			attachments,
		})
	}

	pub fn content(&self) -> &str {
		&self.content
	}

	pub fn attachments(&self) -> Option<&[AttachmentInput]> {
		self.attachments.as_deref()
	}

	pub fn into_parts(self) -> (String, Option<Vec<AttachmentInput>>) {
		(self.content, self.attachments)
	}
}

fn validate_send_message(
	content: &str,
	attachments: Option<&[AttachmentInput]>,
) -> std::result::Result<(), String> {
	if content.trim().is_empty() && attachments.is_none_or(|inputs| inputs.is_empty()) {
		return Err("message must not be empty".to_string());
	}
	if content.chars().count() > MESSAGE_MAX_CHARS {
		return Err(format!("message must not exceed {MESSAGE_MAX_CHARS} characters"));
	}
	if attachments.is_some_and(|inputs| inputs.len() > MAX_ATTACHMENTS) {
		return Err(format!("at most {MAX_ATTACHMENTS} attachments per message"));
	}
	if let Some(inputs) = attachments {
		let mut seen = std::collections::HashSet::new();
		if inputs.iter().any(|input| !seen.insert(input.id)) {
			return Err("attachment ids must be unique".to_string());
		}
	}
	Ok(())
}

impl<'de> Deserialize<'de> for SendMessagePayload {
	/// Construction is the validation: a message must carry text or at least
	/// one attachment, bounded text, and no more than [`MAX_ATTACHMENTS`]
	/// distinct attachments.
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		#[derive(Deserialize)]
		struct Raw {
			content: String,
			attachments: Option<Vec<AttachmentInput>>,
		}

		let raw = Raw::deserialize(deserializer)?;
		validate_send_message(&raw.content, raw.attachments.as_deref())
			.map_err(serde::de::Error::custom)?;
		Ok(Self {
			content: raw.content,
			attachments: raw.attachments,
		})
	}
}

/// Raw request shape for a bulk conversation soft delete or restore.
#[derive(Debug)]
pub struct BulkConversationPayload {
	ids: Vec<ConversationId>,
}

impl BulkConversationPayload {
	pub fn try_new(ids: Vec<ConversationId>) -> Result<Self> {
		if ids.len() > MAX_BULK_CONVERSATIONS {
			return Err(Error::Chat(format!(
				"at most {MAX_BULK_CONVERSATIONS} conversations per request"
			)));
		}
		Ok(Self {
			ids,
		})
	}

	pub fn ids(&self) -> &[ConversationId] {
		&self.ids
	}

	pub fn into_ids(self) -> Vec<ConversationId> {
		self.ids
	}
}

impl<'de> Deserialize<'de> for BulkConversationPayload {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> std::result::Result<Self, D::Error> {
		#[derive(Deserialize)]
		struct Raw {
			ids: Vec<ConversationId>,
		}
		let raw = Raw::deserialize(deserializer)?;
		Self::try_new(raw.ids).map_err(serde::de::Error::custom)
	}
}

#[derive(Debug, Clone, Deserialize)]
pub struct AttachmentInput {
	pub id: AttachmentId,
	/// The stored name, echoed back from the upload response; the pending
	/// file is found under it and every attachment needs it for its stored
	/// name and model metadata.
	#[serde(default)]
	pub file_name: Option<UploadFileName>,
}

// --- Row decoding ---
//
// SQL lives in repository/schemas.rs; this impl decodes its SELECT rows.

impl TryFrom<&rusqlite::Row<'_>> for Conversation {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Conversation {
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			// the insert writes "" for an untitled conversation: empty stays None
			title: row
				.get::<_, Option<String>>("title")?
				.filter(|t| !t.trim().is_empty())
				.map(|t| Title::try_new(&t))
				.transpose()?,
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
			effort: row.get::<_, Option<String>>("effort")?.map(|s| s.parse()).transpose()?,
			artifact_id: row_uuid_opt(row, "artifact_id")?.map(ArtifactId::from),
			container: Container::try_new(
				row_uuid_opt(row, "group_id")?.map(GroupId::from),
				row_uuid_opt(row, "project_id")?.map(ProjectId::from),
			)?,
			private: Private::new(row.get::<_, i64>("private")? != 0),
			created_at: row_datetime(row, "created_at")?,
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for TrashedConversation {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(TrashedConversation {
			id: row_uuid(row, "id")?.into(),
			// the insert writes "" for an untitled conversation: empty stays None
			title: row
				.get::<_, Option<String>>("title")?
				.filter(|t| !t.trim().is_empty())
				.map(|t| Title::try_new(&t))
				.transpose()?,
			artifact_id: row_uuid_opt(row, "artifact_id")?.map(ArtifactId::from),
			updated_at: row_datetime(row, "updated_at")?,
			deleted_at: row_datetime(row, "deleted_at")?,
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for Message {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(Message {
			id: row_uuid(row, "id")?.into(),
			conversation_id: row_uuid(row, "conversation_id")?.into(),
			role: row.get::<_, String>("role")?.parse()?,
			content: row.get("content")?,
			reasoning: row.get("reasoning")?,
			tool_call_id: row
				.get::<_, Option<String>>("tool_call_id")?
				.map(|id| ToolCallId::try_new(&id))
				.transpose()?,
			tool_calls_json: row.get("tool_calls_json")?,
			created_at: row_datetime(row, "created_at")?,
			prompt_tokens: row
				.get::<_, Option<i64>>("prompt_tokens")?
				.map(|v| PromptTokens::new(v.max(0) as u64)),
			completion_tokens: row
				.get::<_, Option<i64>>("completion_tokens")?
				.map(|v| CompletionTokens::new(v.max(0) as u64)),
			cached_tokens: row
				.get::<_, Option<i64>>("cached_tokens")?
				.map(|v| CachedTokens::new(v.max(0) as u64)),
			cost_usd: row.get::<_, Option<f64>>("cost_usd")?.map(CostUsd::try_new).transpose()?,
			attachments: Vec::new(),
		})
	}
}

impl TryFrom<&rusqlite::Row<'_>> for MessageAttachment {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		let size: i64 = row.get("size")?;
		let raw_file_name: String = row.get("file_name")?;
		let file_name = if raw_file_name.trim().is_empty() {
			None
		} else {
			Some(
				UploadFileName::try_new(&raw_file_name)
					.map_err(|e| Error::Database(format!("invalid attachment file_name: {e}")))?,
			)
		};
		Ok(MessageAttachment {
			message_id: row_uuid(row, "message_id")?.into(),
			id: row_uuid(row, "id")?.into(),
			user_id: row_uuid(row, "user_id")?.into(),
			conversation_id: row_uuid(row, "conversation_id")?.into(),
			file_name,
			size: StoredBytes::new(size.max(0) as u64),
			media_type: ServeMediaType::parse(&row.get::<_, String>("media_type")?).ok_or_else(
				|| Error::Database("invalid media_type in attachment row".to_string()),
			)?,
			created_at: row_datetime(row, "created_at")?,
		})
	}
}
