use crate::{Error, Result, services::providers as p};
use futures_util::StreamExt;
use openrouter_rs::{
	OpenRouterClient,
	api::chat::{ChatCompletionRequest, Message},
	types::stream::UnifiedStreamEvent,
	types::{Role, Tool},
};

pub struct OpenRouterProvider {
	client: OpenRouterClient,
}

impl OpenRouterProvider {
	/// `api_key` comes from the user's encrypted store, never from config.
	pub fn new(api_key: &str) -> Result<Self> {
		let client = OpenRouterClient::builder()
			.api_key(api_key)
			.build()
			.map_err(|e| Error::Provider(format!("openrouter client: {e}")))?;
		Ok(Self {
			client,
		})
	}
}

fn to_api_message(m: &p::ChatMessage) -> Result<Message> {
	Ok(match m.role {
		p::ChatRole::System | p::ChatRole::User => {
			Message::new(to_api_role(m.role), m.content.as_str())
		},
		p::ChatRole::Assistant => Message::assistant_with_tool_calls(
			m.content.as_str(),
			m.tool_calls
				.iter()
				.map(|c| openrouter_rs::types::ToolCall::new(&c.id, &c.name, &c.arguments_json))
				.collect(),
		),
		p::ChatRole::Tool => Message::tool_response(
			m.tool_call_id
				.as_deref()
				.ok_or_else(|| Error::Provider("tool message without tool_call_id".to_string()))?,
			m.content.as_str(),
		),
	})
}

fn to_api_role(r: p::ChatRole) -> Role {
	match r {
		p::ChatRole::System => Role::System,
		p::ChatRole::User => Role::User,
		p::ChatRole::Assistant => Role::Assistant,
		p::ChatRole::Tool => Role::Tool,
	}
}

fn to_api_tool(t: &p::ToolDef) -> Tool {
	Tool::new(&t.name, &t.description, t.parameters.clone())
}

impl p::Provider for OpenRouterProvider {
	fn id(&self) -> &'static str {
		"openrouter"
	}

	async fn stream_chat(&self, request: p::ChatRequest) -> Result<p::ProviderStream> {
		// builder setters take &mut and return the builder, so chain on a named local
		let mut builder = ChatCompletionRequest::builder();
		builder
			.model(&request.model)
			.messages(request.messages.iter().map(to_api_message).collect::<Result<Vec<_>>>()?);
		if !request.tools.is_empty() {
			builder.tools(Vec::from_iter(request.tools.iter().map(to_api_tool)));
		}
		let api_request =
			builder.build().map_err(|e| Error::Provider(format!("openrouter request: {e}")))?;

		let api_stream = self
			.client
			.chat()
			.stream_unified(&api_request)
			.await
			.map_err(|e| Error::Provider(format!("openrouter stream: {e}")))?;

		Ok(api_stream.flat_map(|e| futures_util::stream::iter(map_event(e))).boxed())
	}
}

/// Adapt one unified event into zero or more of our events.
fn map_event(event: UnifiedStreamEvent) -> Vec<p::ProviderEvent> {
	match event {
		UnifiedStreamEvent::ContentDelta(text) => vec![p::ProviderEvent::Delta(text)],
		UnifiedStreamEvent::Done {
			finish_reason,
			tool_calls,
			..
		} => vec![p::ProviderEvent::Done {
			tool_calls: tool_calls
				.into_iter()
				.map(|c| p::ToolCall {
					id: c.id,
					name: c.function.name,
					arguments_json: c.function.arguments,
				})
				.collect(),
			finish_reason,
		}],
		UnifiedStreamEvent::ToolDelta(value) => vec![p::ProviderEvent::ToolDelta(value)],
		UnifiedStreamEvent::ReasoningDelta(text) => vec![p::ProviderEvent::ReasoningDelta(text)],
		UnifiedStreamEvent::Error(e) => vec![p::ProviderEvent::Error(e.to_string())],
		// Structured reasoning details / raw payloads are ignored for now
		_ => vec![],
	}
}
