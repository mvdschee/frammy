use crate::core::models::providers::{ProviderApiKey, ProviderId};
use crate::{Error, Result};
use futures_util::stream::BoxStream;
pub use commandcode::CommandCodeProvider;
pub use openrouter::OpenRouterProvider;
use serde_json::Value;
use std::future::Future;

// --- Registration ---
//
// One enum variant + one match arm per provider: adding a provider is a new
// `Provider` impl and a variant here, no call-site changes.

pub enum RegisteredProvider {
	CommandCode(CommandCodeProvider),
	OpenRouter(OpenRouterProvider),
}

impl RegisteredProvider {
	/// Builds the provider registered under `id`, using the user's stored key.
	pub fn for_id(id: &ProviderId, api_key: &ProviderApiKey) -> Result<Self> {
		match id.as_str() {
			"commandcode" => Ok(Self::CommandCode(CommandCodeProvider::new(api_key)?)),
			"openrouter" => Ok(Self::OpenRouter(OpenRouterProvider::new(api_key)?)),
			other => Err(Error::NotFound(format!("unknown or unconfigured provider `{other}`"))),
		}
	}
}

pub mod adapters;
pub mod commandcode;
pub mod openrouter;

// --- Reasoning effort ---

/// How hard the model should reason (`reasoning.effort` on OpenRouter).
/// `None` anywhere up the stack means the provider's default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
	Minimal,
	Low,
	Medium,
	High,
	Xhigh,
	Max,
}

impl Effort {
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Minimal => "minimal",
			Self::Low => "low",
			Self::Medium => "medium",
			Self::High => "high",
			Self::Xhigh => "xhigh",
			Self::Max => "max",
		}
	}
}

impl std::str::FromStr for Effort {
	type Err = Error;

	fn from_str(s: &str) -> Result<Self> {
		match s {
			"minimal" => Ok(Self::Minimal),
			"low" => Ok(Self::Low),
			"medium" => Ok(Self::Medium),
			"high" => Ok(Self::High),
			"xhigh" => Ok(Self::Xhigh),
			"max" => Ok(Self::Max),
			other => Err(Error::Chat(format!("invalid effort level: {other}"))),
		}
	}
}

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

/// Lists the models `id`'s provider currently offers. Needs no API key.
pub async fn list_models(id: &ProviderId) -> Result<Vec<ModelInfo>> {
	match id.as_str() {
		"commandcode" => commandcode::list_models().await,
		"openrouter" => openrouter::list_models().await,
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

/// One message in the conversation, already flattened from storage.
#[derive(Debug, Clone)]
pub struct ChatMessage {
	pub role: ChatRole,
	/// Text content; empty string when the message is only tool calls.
	pub content: String,
	/// For `Tool` messages: the id of the tool call this answers.
	pub tool_call_id: Option<String>,
	/// For `Assistant` messages: the tool calls the model requested.
	pub tool_calls: Vec<ToolCall>,
}

impl ChatMessage {
	pub fn system(content: impl Into<String>) -> Self {
		Self {
			role: ChatRole::System,
			content: content.into(),
			tool_call_id: None,
			tool_calls: Vec::new(),
		}
	}

	pub fn user(content: impl Into<String>) -> Self {
		Self {
			role: ChatRole::User,
			content: content.into(),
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
	/// Tool-related delta, shape depends on the provider/source API. For chat
	/// streams these are partial tool-call fragments; the assembled calls are
	/// guaranteed in the terminal `Done`. The chat UI uses this to show
	/// "calling <tool>…" while arguments still stream in; the tool loop itself
	/// only consumes `Done`.
	ToolDelta(Value),
	/// Terminal: round finished; tool calls are empty for a plain reply.
	Done {
		tool_calls: Vec<ToolCall>,
		finish_reason: Option<String>,
	},
	/// Terminal: transport or parsing failure.
	Error(String),
	/// Generated conversation title. Never produced by a provider; the chat
	/// handler emits it on the same stream after background title generation
	/// completes, so the UI updates the sidebar without refetching.
	Title(String),
}

pub type ProviderStream = BoxStream<'static, ProviderEvent>;

// --- Trait ---

pub trait Provider: Send + Sync {
	/// Stable provider id, e.g. "openrouter" (stored per conversation).
	fn id(&self) -> &'static str;

	/// Stream one round of the conversation. Yields deltas, then one terminal
	/// event. The caller owns tool execution and calls again with the results.
	fn stream_chat(
		&self,
		request: ChatRequest,
	) -> impl Future<Output = Result<ProviderStream>> + Send;
}

impl Provider for RegisteredProvider {
	fn id(&self) -> &'static str {
		match self {
			Self::CommandCode(p) => p.id(),
			Self::OpenRouter(p) => p.id(),
		}
	}

	async fn stream_chat(&self, request: ChatRequest) -> Result<ProviderStream> {
		match self {
			Self::CommandCode(p) => p.stream_chat(request).await,
			Self::OpenRouter(p) => p.stream_chat(request).await,
		}
	}
}
