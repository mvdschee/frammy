// Quick demo: send one chat message to OpenRouter and print the reply.
// Run with: cd prototypes/openrouter-demo && cargo run
// Requires OPENROUTER_API_KEY in the environment (never commit it).

use chrono::Local;
use openrouter_rs::{
	OpenRouterClient,
	api::chat::{ChatCompletionRequest, Message},
	types::{Role, Tool},
};
use serde_json::{Value, json};

const MODEL: &str = "openai/gpt-4o-mini"; // one line to change
const PROMPT: &str = "What time is it right now? Use the tool you have.";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
	// foxguard: ignore[rs/no-unwrap-in-lib]
	let api_key = std::env::var("OPENROUTER_API_KEY")
		.expect("OPENROUTER_API_KEY is not set — export it before running the demo");

	let client = OpenRouterClient::builder().api_key(&api_key).build()?;

	let tool = Tool::new(
		"get_current_time",
		"Returns the current local time as an ISO-8601 string.",
		json!({ "type": "object", "properties": {} }),
	);

	let mut messages = vec![Message::new(Role::User, PROMPT)];

	// max a few rounds so a looping model can't spin forever
	for _ in 0..3 {
		let request = ChatCompletionRequest::builder()
			.model(MODEL)
			.messages(messages.clone())
			.tools(vec![tool.clone()])
			.build()?;

		let response = client.chat().create(&request).await?;
		let choice = &response.choices[0];

		let Some(tool_calls) = choice.tool_calls() else {
			println!("model: {MODEL}");
			println!("reply: {}", choice.content().unwrap_or("<no content>"));
			return Ok(());
		};

		println!("model requested {} tool call(s):", tool_calls.len());

		// replay the assistant message (with its tool calls), then each tool result
		let api_message = Message::try_from(
			// foxguard: ignore[rs/no-unwrap-in-lib]
			choice.message().expect("non-streaming response should carry a message"),
		)?;
		messages.push(api_message);

		for call in tool_calls {
			let args: Value = serde_json::from_str(&call.function.arguments)?;
			println!("  {}({})", call.function.name, call.function.arguments);
			let result = execute_tool(&call.function.name, &args)?;
			println!("    -> {result}");
			messages.push(Message::tool_response(&call.id, result));
		}
	}

	eprintln!("stopped after 3 tool-call rounds — model may be looping");
	std::process::exit(1);
}

fn execute_tool(name: &str, _args: &Value) -> Result<String, Box<dyn std::error::Error>> {
	match name {
		"get_current_time" => Ok(Local::now().to_rfc3339()),
		other => Err(format!("unknown tool: {other}").into()),
	}
}
