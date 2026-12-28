use super::{
	AllowedModel, MAX_MODELS_PER_PROVIDER, MAX_PROVIDERS, MAX_VERIFY_MODELS, MODEL_ID_MAX_CHARS,
	VerifyModelsPayload,
};
use crate::core::models::providers::keys::PROVIDER_ID_MAX_CHARS;

#[test]
fn settings_round_trip_in_the_wire_shape() {
	let raw = r#"{"providers":[{"provider":"openrouter","enabled":true,"zero_retention":true,"models":["openai/gpt-4o-mini"],"context_windows":{"openai/gpt-4o-mini":32768}}],"default_model":{"provider":"openrouter","model":"openai/gpt-4o-mini"}}"#;
	let settings: super::InstanceSettings = serde_json::from_str(raw).expect("valid settings");
	assert_eq!(settings.providers.len(), 1);
	assert_eq!(settings.providers[0].models.as_slice().len(), 1);
	assert_eq!(
		settings.providers[0]
			.context_windows
			.get(&AllowedModel::try_new("openai/gpt-4o-mini").unwrap()),
		Some(&super::ContextWindow::try_new(32768).unwrap())
	);
	let value = serde_json::to_value(&settings).expect("serialize settings");
	assert!(value["providers"].is_array());
	assert!(value["providers"][0]["models"].is_array());
	assert!(value["providers"][0]["context_windows"].is_object());
}

#[test]
fn provider_and_model_arrays_are_capped_at_deserialization() {
	let mut providers = Vec::new();
	for i in 0..=MAX_PROVIDERS {
		providers.push(serde_json::json!({
			"provider": format!("p{i}"),
			"enabled": true,
			"zero_retention": true,
			"models": []
		}));
	}
	let body = serde_json::json!({ "providers": providers }).to_string();
	assert!(serde_json::from_str::<super::InstanceSettings>(&body).is_err());

	let mut models = Vec::new();
	for i in 0..=MAX_MODELS_PER_PROVIDER {
		models.push(format!("model-{i}"));
	}
	let body = serde_json::json!({
		"providers": [{"provider":"openrouter","enabled":true,"zero_retention":true,"models":models}]
	})
	.to_string();
	assert!(serde_json::from_str::<super::InstanceSettings>(&body).is_err());

	let mut windows = serde_json::Map::new();
	for i in 0..=MAX_MODELS_PER_PROVIDER {
		windows.insert(format!("model-{i}"), serde_json::json!(4096));
	}
	let body = serde_json::json!({
		"providers": [{
			"provider":"openrouter",
			"enabled":true,
			"zero_retention":true,
			"models":[],
			"context_windows": windows
		}]
	})
	.to_string();
	assert!(serde_json::from_str::<super::InstanceSettings>(&body).is_err());
}

#[test]
fn provider_and_model_ids_and_verify_batches_are_bounded() {
	let long_model = "m".repeat(MODEL_ID_MAX_CHARS + 1);
	assert!(AllowedModel::try_new(&long_model).is_err());
	assert!(AllowedModel::try_new(&"m".repeat(MODEL_ID_MAX_CHARS)).is_ok());
	let long_provider = "p".repeat(PROVIDER_ID_MAX_CHARS + 1);
	let body = serde_json::json!({
		"providers": [{"provider": long_provider,"enabled":true,"zero_retention":true,"models":[]}]
	})
	.to_string();
	assert!(serde_json::from_str::<super::InstanceSettings>(&body).is_err());

	let mut models = Vec::new();
	for i in 0..=MAX_VERIFY_MODELS {
		models.push(AllowedModel::try_new(&format!("model-{i}")).unwrap());
	}
	assert!(VerifyModelsPayload::try_new(models.clone()).is_err());
	let body = serde_json::to_string(
		&serde_json::json!({ "models": models.iter().map(|m| m.as_str()).collect::<Vec<_>>() }),
	)
	.unwrap();
	assert!(serde_json::from_str::<VerifyModelsPayload>(&body).is_err());
	let body = serde_json::json!({ "models": ["one", "two"] }).to_string();
	assert!(serde_json::from_str::<VerifyModelsPayload>(&body).is_ok());
}
