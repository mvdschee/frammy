//! Provider API: the public surface for listing models and streaming chat
//! completions. Adapters are an implementation detail; callers use
//! [`RegisteredProvider`] or the module-level [`list_models`] and
//! [`stream_chat_completion`] functions.

use crate::{
	Error, ProviderError, Result,
	core::models::{
		chat::conversations::{ConversationId, MediaType},
		config::LocalModelsUrl,
		providers::keys::{Effort, ProviderApiKey, ProviderId},
		settings::ZeroRetention,
		usage::{
			AccountBalance, CachedTokens, CompletionTokens, CostUsd, PromptTokens, SpendLimit,
			SpentMonth, SpentTotal,
		},
	},
};
pub use commandcode::CommandCodeProvider;
use futures_util::stream::BoxStream;
pub use local::LocalProvider;
pub use openrouter::OpenRouterProvider;
pub use runware::RunwareProvider;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::future::Future;

// --- Registration ---
//
// Adding a provider takes four edits, all in this module tree: a `Provider`
// impl (its own file), a variant here, an arm in `for_id` and an arm in
// `list_models`. No code outside this module changes. The exception is
// `local`: its base URL is the `LOCAL_MODELS_URL` config value, threaded in
// by every caller.

pub enum RegisteredProvider {
	CommandCode(CommandCodeProvider),
	OpenRouter(OpenRouterProvider),
	Runware(RunwareProvider),
	Local(LocalProvider),
}

/// Keyed providers reject an empty key with the same message `load_key`
/// produces, so callers may pass the empty key they fall back to for `local`.
fn require_key<'a>(id: &ProviderId, key: &'a ProviderApiKey) -> Result<&'a ProviderApiKey> {
	(!key.expose().trim().is_empty())
		.then_some(key)
		.ok_or_else(|| Error::NotFound(format!("no api key configured for provider {id}")))
}

impl RegisteredProvider {
	/// Builds the provider registered under `id`, using the user's stored key.
	/// The `local` provider uses the key only when the server requires a token
	/// (LM Studio's optional authentication); it still needs the
	/// `local_models_url` config value.
	pub fn for_id(
		id: &ProviderId,
		api_key: &ProviderApiKey,
		local_models_url: Option<&LocalModelsUrl>,
	) -> Result<Self> {
		match id.as_str() {
			"commandcode" => {
				Ok(Self::CommandCode(CommandCodeProvider::new(require_key(id, api_key)?)))
			},
			"openrouter" => {
				Ok(Self::OpenRouter(OpenRouterProvider::new(require_key(id, api_key)?)))
			},
			"runware" => Ok(Self::Runware(RunwareProvider::new(require_key(id, api_key)?))),
			"local" => Ok(Self::Local(LocalProvider::new(require_url(local_models_url)?, api_key))),
			other => Err(Error::NotFound(format!("unknown or unconfigured provider `{other}`"))),
		}
	}

	/// Lists the models this provider offers.
	pub async fn list_models(
		&self,
		api_key: Option<&ProviderApiKey>,
		local_models_url: Option<&LocalModelsUrl>,
	) -> Result<Vec<ModelInfo>> {
		match self {
			Self::CommandCode(_) => commandcode::list_models().await,
			Self::OpenRouter(_) => openrouter::list_models().await,
			Self::Runware(_) => {
				runware::list_models(api_key.ok_or_else(|| {
					Error::NotFound("no api key configured for Runware".to_string())
				})?)
				.await
			},
			Self::Local(_) => local::list_models(require_url(local_models_url)?, api_key).await,
		}
	}
}

pub mod adapters;
pub mod commandcode;
pub mod local;
pub mod openrouter;
pub mod runware;

// --- Model listing ---

/// A model a provider offers, as shown in the picker UI. Only what the UI
/// needs; the full provider payload is discarded here.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ModelInfo {
	pub id: String,
	pub name: String,
	pub context_length: Option<u64>,
	/// USD per 1M tokens, prompt and completion; `None` when unknown/free.
	pub pricing: Option<ModelPricing>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ModelPricing {
	pub prompt: f64,
	pub completion: f64,
	pub cache_read: Option<f64>,
	pub cache_write: Option<f64>,
}

/// Lists the models `id`'s provider currently offers. The listing is public
/// for most providers; Runware's needs the user's key, passed when stored,
/// and `local` needs the config value threaded in.
pub async fn list_models(
	id: &ProviderId,
	api_key: Option<&ProviderApiKey>,
	local_models_url: Option<&LocalModelsUrl>,
) -> Result<Vec<ModelInfo>> {
	match id.as_str() {
		"commandcode" => commandcode::list_models().await,
		"openrouter" => openrouter::list_models().await,
		"runware" => {
			runware::list_models(api_key.ok_or_else(|| {
				Error::NotFound(format!("no api key configured for provider {id}"))
			})?)
			.await
		},
		"local" => local::list_models(require_url(local_models_url)?, api_key).await,
		other => Err(Error::NotFound(format!("unknown or unconfigured provider `{other}`"))),
	}
}

/// The `local` provider's base URL, when configured; `LOCAL_MODELS_URL` unset
/// disables the provider with the message the admin sees.
fn require_url(local_models_url: Option<&LocalModelsUrl>) -> Result<&LocalModelsUrl> {
	local_models_url.ok_or_else(|| {
		Error::NotFound("local provider not configured: set LOCAL_MODELS_URL".to_string())
	})
}

// --- Request/response types ---

/// Who sent a [`ChatMessage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
	System,
	User,
	Assistant,
	/// Result of a tool call from the previous assistant turn.
	Tool,
}

impl From<crate::core::models::chat::conversations::ChatRole> for ChatRole {
	fn from(role: crate::core::models::chat::conversations::ChatRole) -> Self {
		match role {
			crate::core::models::chat::conversations::ChatRole::System => Self::System,
			crate::core::models::chat::conversations::ChatRole::User => Self::User,
			crate::core::models::chat::conversations::ChatRole::Assistant => Self::Assistant,
			crate::core::models::chat::conversations::ChatRole::Tool => Self::Tool,
		}
	}
}

/// Message content: plain text, or text plus images (user turns and
/// `view_image` tool results).
#[derive(Debug, Clone)]
pub enum ChatContent {
	Text(String),
	Multimodal(Vec<ChatPart>),
}

impl ChatContent {
	/// The text of a `Text` content. System and assistant messages must always
	/// be `Text`; `Multimodal` there is a bug, so callers unwrap with
	/// `text()`.
	pub fn text(&self) -> Result<&String> {
		match self {
			Self::Text(text) => Ok(text),
			Self::Multimodal(_) => Err(Error::Provider(ProviderError::InvalidRequest)),
		}
	}
}

/// One part of a multimodal message. `data` is base64 without the `data:`
/// prefix.
#[derive(Debug, Clone)]
pub enum ChatPart {
	Text(String),
	Image {
		media_type: MediaType,
		data: String,
	},
}

/// One message in the conversation, already flattened from storage.
#[derive(Debug, Clone)]
pub struct ChatMessage {
	pub role: ChatRole,
	/// Text content; empty string when the message is only tool calls.
	pub content: ChatContent,
	/// For `Tool` messages: the id of the tool call this answers.
	pub tool_call_id: Option<String>,
	/// For `Assistant` messages: the tool calls the model requested.
	pub tool_calls: Vec<ToolCall>,
}

impl ChatMessage {
	pub fn system(content: impl Into<String>) -> Self {
		Self {
			role: ChatRole::System,
			content: ChatContent::Text(content.into()),
			tool_call_id: None,
			tool_calls: Vec::new(),
		}
	}

	pub fn user(content: impl Into<String>) -> Self {
		Self {
			role: ChatRole::User,
			content: ChatContent::Text(content.into()),
			tool_call_id: None,
			tool_calls: Vec::new(),
		}
	}
}

/// A tool the model may call. `parameters` is a JSON Schema object.
#[derive(Debug, Clone)]
pub struct ToolDef {
	pub name: String,
	pub description: String,
	pub parameters: Value,
}

/// One tool call as requested by the model (or replayed from history).
/// Arguments stay the raw JSON string the model produced.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ToolCall {
	pub id: String,
	pub name: String,
	pub arguments_json: String,
}

/// Bounded metadata for one streamed tool-call fragment: the call index, the
/// call id once known and the name assembled so far. The full arguments are
/// sent only in the terminal `Done` call list, so the stream never clones an
/// ever-growing argument string for every delta.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ToolCallDelta {
	pub index: usize,
	pub id: Option<String>,
	pub name: String,
}

/// One `stream_chat` round: model, messages and the tools it may call.
#[derive(Debug, Clone)]
pub struct ChatRequest {
	pub model: String,
	pub messages: Vec<ChatMessage>,
	pub tools: Vec<ToolDef>,
	/// Reasoning effort; `None` = provider default.
	pub effort: Option<Effort>,
	/// Route only through endpoints that promise zero data retention.
	pub zero_retention: ZeroRetention,
	/// The per-conversation session id some providers want on every request
	/// (Command Code groups a conversation's requests under it); `None` =
	/// not conversation-tied, no header goes out.
	pub session_id: Option<String>,
}

/// One stable session id per conversation: a one-way hash of the
/// conversation id, so the internal id scheme never leaves the machine in a
/// header while every request in that conversation still reports the same
/// printable value.
pub fn session_id(conversation_id: &ConversationId) -> String {
	let digest = Sha256::digest(conversation_id.to_string().as_bytes());
	digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

// --- Event stream ---

/// Token usage (and optionally cost) a provider reported for one request.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Usage {
	pub prompt_tokens: PromptTokens,
	pub completion_tokens: CompletionTokens,
	pub cached_tokens: Option<CachedTokens>,
	/// USD for the whole request, when the provider reports it.
	pub cost: Option<CostUsd>,
}

/// Account-level spend for the stored key, when the provider exposes it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AccountUsage {
	pub balance: Option<AccountBalance>,
	pub spent_total: SpentTotal,
	pub spent_month: Option<SpentMonth>,
	pub limit: Option<SpendLimit>,
}

/// Why the provider ended the round (the `finish_reason` field of the
/// OpenAI-style stream). Serializes as its lowercase wire form.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
	Stop,
	ToolCalls,
	Length,
	ContentFilter,
	/// Anything else the provider sends, verbatim.
	Other(String),
}

impl FinishReason {
	/// Parses the wire form; unknown values stay verbatim in `Other` rather
	/// than breaking a provider that invents a reason.
	pub fn parse(s: &str) -> Self {
		match s {
			"stop" => Self::Stop,
			"tool_calls" => Self::ToolCalls,
			"length" => Self::Length,
			"content_filter" => Self::ContentFilter,
			other => Self::Other(other.to_string()),
		}
	}
}

/// Provider events, in order. `Delta`s come first, then exactly one terminal
/// event (`Done` or `Error`). Terminal `Done` carries the assembled tool calls.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEvent {
	/// Text delta from the model.
	Delta(String),
	/// Thinking/reasoning delta from a reasoning model (e.g. Claude, GPT-5,
	/// DeepSeek-R1). The chat UI can render it separately from `Delta`; the
	/// tool loop ignores it. Not persisted in v1.
	ReasoningDelta(String),
	/// A tool-call fragment merged into its call: bounded metadata only (the
	/// call index, its id when known and its name so far). The chat UI shows
	/// the name while the call streams in; the assembled calls with their
	/// arguments are guaranteed in the terminal `Done` and are the only thing
	/// the tool loop consumes.
	ToolDelta(ToolCallDelta),
	/// Terminal: round finished; tool calls are empty for a plain reply.
	Done {
		tool_calls: Vec<ToolCall>,
		finish_reason: Option<FinishReason>,
		usage: Option<Usage>,
	},
	/// Terminal: typed provider failure (transport, parse, limit, rejection).
	Error(ProviderError),
}

pub type ProviderStream = BoxStream<'static, ProviderEvent>;

// --- Trait ---

pub trait Provider: Send + Sync {
	/// Stream one round of the conversation. Yields deltas, then one terminal
	/// event. The caller owns tool execution and calls again with the results.
	fn stream_chat(
		&self,
		request: ChatRequest,
	) -> impl Future<Output = Result<ProviderStream>> + Send;

	/// Current account spend for the stored key, when the provider exposes it.
	/// `None` means the provider has no such endpoint.
	fn account_usage(
		&self,
		_api_key: &ProviderApiKey,
	) -> impl Future<Output = Result<Option<AccountUsage>>> + Send {
		std::future::ready(Ok(None))
	}
}

impl Provider for RegisteredProvider {
	async fn stream_chat(&self, request: ChatRequest) -> Result<ProviderStream> {
		match self {
			Self::CommandCode(p) => p.stream_chat(request).await,
			Self::OpenRouter(p) => p.stream_chat(request).await,
			Self::Runware(p) => p.stream_chat(request).await,
			Self::Local(p) => p.stream_chat(request).await,
		}
	}

	async fn account_usage(&self, api_key: &ProviderApiKey) -> Result<Option<AccountUsage>> {
		match self {
			Self::CommandCode(p) => p.account_usage(api_key).await,
			Self::OpenRouter(p) => p.account_usage(api_key).await,
			Self::Runware(p) => p.account_usage(api_key).await,
			Self::Local(p) => p.account_usage(api_key).await,
		}
	}
}
