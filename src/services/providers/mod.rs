//! Provider API: the public surface for listing models and streaming chat
//! completions. Adapters are an implementation detail; callers use
//! [`RegisteredProvider`] or the module-level [`list_models`] and
//! [`stream_chat_completion`] functions.

use crate::{
	Error, Result,
	core::models::providers::{Effort, ProviderApiKey, ProviderId},
};
pub use commandcode::CommandCodeProvider;
use futures_util::stream::BoxStream;
pub use openrouter::OpenRouterProvider;
pub use runware::RunwareProvider;
use serde_json::Value;
use std::future::Future;

// --- Registration ---
//
// Adding a provider takes four edits, all in this module tree: a `Provider`
// impl (its own file), a variant here, an arm in `for_id` and an arm in
// `list_models`. No code outside this module changes.

pub enum RegisteredProvider {
	CommandCode(CommandCodeProvider),
	OpenRouter(OpenRouterProvider),
	Runware(RunwareProvider),
}

impl RegisteredProvider {
	/// Builds the provider registered under `id`, using the user's stored key.
	pub fn for_id(id: &ProviderId, api_key: &ProviderApiKey) -> Result<Self> {
		match id.as_str() {
			"commandcode" => Ok(Self::CommandCode(CommandCodeProvider::new(api_key))),
			"openrouter" => Ok(Self::OpenRouter(OpenRouterProvider::new(api_key))),
			"runware" => Ok(Self::Runware(RunwareProvider::new(api_key))),
			other => Err(Error::NotFound(format!("unknown or unconfigured provider `{other}`"))),
		}
	}

	/// Lists the models this provider offers.
	pub async fn list_models(&self, api_key: Option<&ProviderApiKey>) -> Result<Vec<ModelInfo>> {
		match self {
			Self::CommandCode(_) => commandcode::list_models().await,
			Self::OpenRouter(_) => openrouter::list_models().await,
			Self::Runware(_) => {
				runware::list_models(api_key.ok_or_else(|| {
					Error::NotFound("no api key configured for Runware".to_string())
				})?)
				.await
			},
		}
	}
}

pub mod adapters;
pub mod commandcode;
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
/// for most providers; Runware's needs the user's key, passed when stored.
pub async fn list_models(
	id: &ProviderId,
	api_key: Option<&ProviderApiKey>,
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
		other => Err(Error::NotFound(format!("unknown or unconfigured provider `{other}`"))),
	}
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

impl From<crate::core::models::chat::ChatRole> for ChatRole {
	fn from(role: crate::core::models::chat::ChatRole) -> Self {
		match role {
			crate::core::models::chat::ChatRole::System => Self::System,
			crate::core::models::chat::ChatRole::User => Self::User,
			crate::core::models::chat::ChatRole::Assistant => Self::Assistant,
			crate::core::models::chat::ChatRole::Tool => Self::Tool,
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
			Self::Multimodal(_) => Err(Error::Provider(
				"multimodal content is only valid on user messages and tool results".to_string(),
			)),
		}
	}
}

/// One part of a multimodal message. `data` is base64 without the `data:`
/// prefix.
#[derive(Debug, Clone)]
pub enum ChatPart {
	Text(String),
	Image {
		media_type: String,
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

/// One `stream_chat` round: model, messages and the tools it may call.
#[derive(Debug, Clone)]
pub struct ChatRequest {
	pub model: String,
	pub messages: Vec<ChatMessage>,
	pub tools: Vec<ToolDef>,
	/// Reasoning effort; `None` = provider default.
	pub effort: Option<Effort>,
	/// Route only through endpoints that promise zero data retention.
	pub zero_retention: bool,
}

// --- Event stream ---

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
	/// A tool-call fragment merged into its call: the call's id, name and
	/// arguments as assembled at this point (the arguments may be an
	/// incomplete JSON string). The chat UI shows the name while the call
	/// streams in; the assembled calls are guaranteed in the terminal `Done`
	/// and are the only thing the tool loop consumes.
	ToolDelta(ToolCall),
	/// Terminal: round finished; tool calls are empty for a plain reply.
	Done {
		tool_calls: Vec<ToolCall>,
		finish_reason: Option<String>,
	},
	/// Terminal: transport or parsing failure.
	Error(String),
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
}

impl Provider for RegisteredProvider {
	async fn stream_chat(&self, request: ChatRequest) -> Result<ProviderStream> {
		match self {
			Self::CommandCode(p) => p.stream_chat(request).await,
			Self::OpenRouter(p) => p.stream_chat(request).await,
			Self::Runware(p) => p.stream_chat(request).await,
		}
	}
}
