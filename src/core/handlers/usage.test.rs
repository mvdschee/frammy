use crate::{
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::usage,
		models::{
			auth::UserId,
			filesystem::SafePath,
			providers::keys::ProviderId,
			settings::AllowedModel,
			usage::{
				ActiveMonths, CacheReadRate, CachedTokens, CompletionRate, CompletionTokens,
				CostUsd, Months, PricingPayload, PromptRate, PromptTokens,
			},
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::providers::{self, Usage},
	utils::{TestDir, seed_user},
};
use chrono::{Duration, Utc};
use uuid::Uuid;

fn test_db() -> crate::Result<(Database, TestDir)> {
	let dir = TestDir::named(&format!("frammy-usage-test-{}", Uuid::new_v4()))?;
	let db = Database::open(
		&SafePath::new(&format!("{}/{STORE_DB_FILE}", dir.path_str()))?,
		&SafePath::new(&format!("{}/{STORE_KEY_FILE}", dir.path_str()))?,
	)?;
	Ok((db, dir))
}

fn provider(id: &str) -> crate::Result<ProviderId> {
	ProviderId::try_new(id)
}

fn model(id: &str) -> crate::Result<AllowedModel> {
	AllowedModel::try_new(id)
}

fn payload(
	provider_id: &str,
	model_id: &str,
	prompt: f64,
	completion: f64,
) -> crate::Result<PricingPayload> {
	Ok(PricingPayload {
		provider: provider(provider_id)?,
		model: model(model_id)?,
		prompt: Some(PromptRate::try_new(prompt)?),
		completion: Some(CompletionRate::try_new(completion)?),
		cache_read: None,
		cache_write: None,
	})
}

fn missing(label: &str) -> crate::Error {
	crate::Error::Chat(format!("test fixture missing {label}"))
}

fn insert_conversation(
	db: &Database,
	user_id: UserId,
	provider_id: &str,
	model_id: &str,
) -> crate::Result<Uuid> {
	let id = Uuid::new_v4();
	let now = Utc::now().to_rfc3339();
	db.execute(
		schemas::CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user_id.to_string()),
			DbValue::Text("t".to_string()),
			DbValue::Text(provider_id.to_string()),
			DbValue::Text(model_id.to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Integer(0),
			DbValue::Text(now.clone()),
			DbValue::Text(now),
		],
	)?;
	Ok(id)
}

#[allow(clippy::too_many_arguments)]
fn insert_assistant_message(
	db: &Database,
	user_id: UserId,
	conversation_id: Uuid,
	created_at: &str,
	prompt: Option<u64>,
	completion: Option<u64>,
	cached: Option<u64>,
	cost: Option<f64>,
) -> crate::Result<()> {
	db.execute(
		schemas::MESSAGES_INSERT,
		vec![
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text("assistant".to_string()),
			DbValue::Text("hello".to_string()),
			DbValue::Text(String::new()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(created_at.to_string()),
			DbValue::from_option_integer(prompt.map(|v| v as i64)),
			DbValue::from_option_integer(completion.map(|v| v as i64)),
			DbValue::from_option_integer(cached.map(|v| v as i64)),
			DbValue::from_option_real(cost),
			DbValue::Text(user_id.to_string()),
		],
	)?;
	Ok(())
}

fn seed_models(
	prompt: f64,
	completion: f64,
	cache_read: Option<f64>,
	cache_write: Option<f64>,
) -> Vec<providers::ModelInfo> {
	vec![providers::ModelInfo {
		id: "openai/gpt-4o-mini".to_string(),
		name: "GPT-4o mini".to_string(),
		context_length: None,
		pricing: Some(providers::ModelPricing {
			prompt,
			completion,
			cache_read,
			cache_write,
		}),
	}]
}

#[test]
fn report_groups_by_month_and_provider_and_scopes_to_the_caller() -> crate::Result<()> {
	let (db, _dir) = test_db()?;
	let owner = seed_user(&db, Uuid::new_v4().into());
	let other = seed_user(&db, Uuid::new_v4().into());
	let now = Utc::now();
	let this_month = now.to_rfc3339();
	let previous = (usage::month_window_start(now, 2) + Duration::days(3)).to_rfc3339();

	let openrouter = insert_conversation(&db, owner, "openrouter", "openai/gpt-4o-mini")?;
	let commandcode = insert_conversation(&db, owner, "commandcode", "deepseek/deepseek-v4-flash")?;
	let runware = insert_conversation(&db, owner, "runware", "runware:image@1")?;
	let foreign = insert_conversation(&db, other, "openrouter", "openai/gpt-4o-mini")?;

	insert_assistant_message(
		&db,
		owner,
		openrouter,
		&this_month,
		Some(100),
		Some(20),
		Some(10),
		Some(0.5),
	)?;
	insert_assistant_message(
		&db,
		owner,
		openrouter,
		&previous,
		Some(50),
		Some(10),
		None,
		Some(0.25),
	)?;
	insert_assistant_message(
		&db,
		owner,
		commandcode,
		&this_month,
		Some(200),
		Some(40),
		None,
		Some(0.1),
	)?;
	// Runware image generation: cost only, tokens NULL; not estimated.
	insert_assistant_message(&db, owner, runware, &this_month, None, None, None, Some(0.05))?;
	insert_assistant_message(
		&db,
		other,
		foreign,
		&this_month,
		Some(999),
		Some(999),
		None,
		Some(9.9),
	)?;

	let report = usage::get_usage_report(&db, owner, Some(Months::new(2)))?;
	assert_eq!(report.months.len(), 2);

	let current = &report.months[0];
	assert_eq!(current.month.as_str(), now.format("%Y-%m").to_string());
	assert_eq!(current.providers.len(), 3);
	let or_row = current
		.providers
		.iter()
		.find(|p| p.provider.as_str() == "openrouter")
		.ok_or_else(|| missing("openrouter row"))?;
	assert_eq!(or_row.prompt_tokens, Some(PromptTokens::new(100)));
	assert_eq!(or_row.cached_tokens, Some(CachedTokens::new(10)));
	assert_eq!(or_row.cost_usd, Some(CostUsd::try_new(0.5)?));
	assert!(!or_row.estimated.value());
	let cc_row = current
		.providers
		.iter()
		.find(|p| p.provider.as_str() == "commandcode")
		.ok_or_else(|| missing("commandcode row"))?;
	assert_eq!(cc_row.prompt_tokens, Some(PromptTokens::new(200)));
	assert!(cc_row.estimated.value());
	let rw_row = current
		.providers
		.iter()
		.find(|p| p.provider.as_str() == "runware")
		.ok_or_else(|| missing("runware row"))?;
	assert_eq!(rw_row.prompt_tokens, None);
	assert_eq!(rw_row.completion_tokens, None);
	assert_eq!(rw_row.cost_usd, Some(CostUsd::try_new(0.05)?));
	assert!(!rw_row.estimated.value());

	let openrouter_total = report
		.providers
		.iter()
		.find(|p| p.provider.as_str() == "openrouter")
		.ok_or_else(|| missing("openrouter total"))?;
	assert_eq!(openrouter_total.months, ActiveMonths::new(2));
	assert_eq!(openrouter_total.prompt_tokens, Some(PromptTokens::new(150)));
	assert_eq!(openrouter_total.completion_tokens, Some(CompletionTokens::new(30)));
	let total_cost = openrouter_total.cost_usd.ok_or_else(|| missing("openrouter cost"))?.value();
	assert!((total_cost - 0.75).abs() < 1e-9);
	assert!(!openrouter_total.estimated.value());
	assert!(!report.providers.iter().any(|p| p.prompt_tokens == Some(PromptTokens::new(999))));
	Ok(())
}

#[test]
fn pricing_seeds_update_but_never_clobber_manual_overrides() -> crate::Result<()> {
	let (db, _dir) = test_db()?;
	let openrouter = provider("openrouter")?;
	let gpt = model("openai/gpt-4o-mini")?;
	let selected = vec![gpt.clone()];
	let models = seed_models(0.15, 0.6, Some(0.075), None);
	let mut catalog = models.clone();
	catalog.push(providers::ModelInfo {
		id: "openai/unselected".to_string(),
		name: "Unselected".to_string(),
		context_length: None,
		pricing: Some(providers::ModelPricing {
			prompt: 9.0,
			completion: 9.0,
			cache_read: None,
			cache_write: None,
		}),
	});

	// Only a selected model's published rates are seeded.
	usage::seed_pricing(&db, &openrouter, &catalog, &selected)?;
	let seeded = usage::list_pricing(&db)?;
	assert_eq!(seeded.len(), 1);
	assert!(!seeded[0].manual.value());
	assert_eq!(seeded[0].prompt, Some(PromptRate::try_new(0.15)?));

	// A refresh updates a seeded row.
	usage::seed_pricing(
		&db,
		&openrouter,
		&seed_models(0.2, 0.7, Some(0.08), Some(0.2)),
		&selected,
	)?;
	assert_eq!(usage::list_pricing(&db)?[0].prompt, Some(PromptRate::try_new(0.2)?));

	// An admin override is marked manual and survives the next seed.
	usage::set_pricing(&db, &payload("openrouter", "openai/gpt-4o-mini", 1.0, 2.0)?)?;
	usage::seed_pricing(&db, &openrouter, &models, &selected)?;
	let rows = usage::list_pricing(&db)?;
	assert_eq!(rows.len(), 1);
	assert!(rows[0].manual.value());
	assert_eq!(rows[0].prompt, Some(PromptRate::try_new(1.0)?));
	assert_eq!(rows[0].completion, Some(CompletionRate::try_new(2.0)?));

	usage::delete_pricing(&db, &openrouter, &gpt)?;
	assert!(usage::delete_pricing(&db, &openrouter, &gpt).is_err());
	Ok(())
}

#[test]
fn pricing_seed_is_all_or_nothing_on_an_invalid_rate() -> crate::Result<()> {
	let (db, _dir) = test_db()?;
	let openrouter = provider("openrouter")?;
	let selected = vec![model("good")?, model("bad")?];
	let models = vec![
		providers::ModelInfo {
			id: "good".to_string(),
			name: "Good".to_string(),
			context_length: None,
			pricing: Some(providers::ModelPricing {
				prompt: 0.1,
				completion: 0.2,
				cache_read: None,
				cache_write: None,
			}),
		},
		providers::ModelInfo {
			id: "bad".to_string(),
			name: "Bad".to_string(),
			context_length: None,
			pricing: Some(providers::ModelPricing {
				prompt: 0.3,
				completion: -1.0,
				cache_read: None,
				cache_write: None,
			}),
		},
	];

	let err = usage::seed_pricing(&db, &openrouter, &models, &selected);
	assert!(matches!(err, Err(crate::Error::Chat(_))));
	assert!(usage::list_pricing(&db)?.is_empty(), "no partial seed may survive a failure");
	Ok(())
}

#[test]
fn cost_is_reported_when_given_else_computed_from_rates_else_none() -> crate::Result<()> {
	let (db, _dir) = test_db()?;
	let commandcode = provider("commandcode")?;
	let deepseek = model("deepseek/deepseek-v4-flash")?;
	let usage_with_cached = Usage {
		prompt_tokens: PromptTokens::new(1_000_000),
		completion_tokens: CompletionTokens::new(500_000),
		cached_tokens: Some(CachedTokens::new(200_000)),
		cost: None,
	};

	// No row at all: no cost.
	assert_eq!(usage::resolve_cost(&db, &commandcode, &deepseek, &usage_with_cached)?, None);

	// Rates present: prompt + completion + cached, per 1M tokens.
	let mut rates = payload("commandcode", "deepseek/deepseek-v4-flash", 0.1, 0.4)?;
	rates.cache_read = Some(CacheReadRate::try_new(0.05)?);
	usage::set_pricing(&db, &rates)?;
	let computed = usage::resolve_cost(&db, &commandcode, &deepseek, &usage_with_cached)?
		.ok_or_else(|| missing("computed cost"))?
		.value();
	// 1*0.1 + 0.5*0.4 + 0.2*0.05 = 0.31
	assert!((computed - 0.31).abs() < 1e-9);

	// A provider-reported cost always wins over the table.
	let reported = Usage {
		cost: Some(CostUsd::try_new(1.25)?),
		..usage_with_cached.clone()
	};
	let expected = Some(CostUsd::try_new(1.25)?);
	assert_eq!(usage::resolve_cost(&db, &commandcode, &deepseek, &reported)?, expected);
	Ok(())
}

#[test]
fn pricing_rejects_negative_rates() {
	assert!(PromptRate::try_new(-1.0).is_err());
	assert!(PromptRate::try_new(f64::NAN).is_err());
	assert!(CostUsd::try_new(-0.01).is_err());
	assert!(PromptRate::try_new(0.0).is_ok());
}

#[test]
fn task_type_is_a_closed_set() -> crate::Result<()> {
	use std::str::FromStr as _;
	assert_eq!(crate::core::models::usage::TaskType::from_str("memories")?.as_str(), "memories");
	assert!(crate::core::models::usage::TaskType::from_str("everything").is_err());
	// the wire form round-trips through serde's lowercase rename
	let json = serde_json::to_string(&crate::core::models::usage::TaskType::Memories)
		.expect("serializable");
	assert_eq!(json, "\"memories\"");
	Ok(())
}

#[test]
fn report_splits_chat_from_background_tasks() -> crate::Result<()> {
	let (db, _dir) = test_db()?;
	let owner = seed_user(&db, Uuid::new_v4().into());
	let now = Utc::now();

	// One chat round on the messages table.
	let conversation = insert_conversation(&db, owner, "openrouter", "openai/gpt-4o-mini")?;
	insert_assistant_message(
		&db,
		owner,
		conversation,
		&now.to_rfc3339(),
		Some(100),
		Some(20),
		None,
		Some(0.5),
	)?;

	// Two background-task calls recorded through the ledger, one with
	// pricing so the cost is computed.
	usage::set_pricing(&db, &payload("commandcode", "deepseek/deepseek-v4-flash", 0.1, 0.4)?)?;
	let commandcode = provider("commandcode")?;
	let deepseek = model("deepseek/deepseek-v4-flash")?;
	let reported = Usage {
		prompt_tokens: PromptTokens::new(1000),
		completion_tokens: CompletionTokens::new(500),
		cached_tokens: None,
		cost: None,
	};
	usage::record_task_usage(
		&db,
		owner,
		&commandcode,
		&deepseek,
		crate::core::models::usage::TaskType::Memories,
		&reported,
	)?;
	db.execute(
		schemas::USAGE_EVENTS_INSERT,
		vec![
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(owner.to_string()),
			DbValue::Text("commandcode".to_string()),
			DbValue::Text("deepseek/deepseek-v4-flash".to_string()),
			DbValue::Text("compaction".to_string()),
			DbValue::from_option_integer(Some(300)),
			DbValue::from_option_integer(Some(50)),
			DbValue::Null,
			DbValue::from_option_real(Some(0.02)),
			DbValue::Text(now.to_rfc3339()),
		],
	)?;

	let report = usage::get_usage_report(&db, owner, Some(Months::new(1)))?;
	let current = report.task_months.first().ok_or_else(|| missing("task month"))?;
	assert_eq!(current.tasks.len(), 3);

	let chat = current
		.tasks
		.iter()
		.find(|t| t.task_type.as_str() == "chat")
		.ok_or_else(|| missing("chat row"))?;
	assert_eq!(chat.prompt_tokens, Some(PromptTokens::new(100)));
	assert_eq!(chat.cost_usd, Some(CostUsd::try_new(0.5)?));

	let memories = current
		.tasks
		.iter()
		.find(|t| t.task_type.as_str() == "memories")
		.ok_or_else(|| missing("memories row"))?;
	// 1000 * 0.1 / 1M + 500 * 0.4 / 1M = 0.0003
	let cost = memories.cost_usd.ok_or_else(|| missing("memories cost"))?.value();
	assert!((cost - 0.0003).abs() < 1e-9);

	let compaction = current
		.tasks
		.iter()
		.find(|t| t.task_type.as_str() == "compaction")
		.ok_or_else(|| missing("compaction row"))?;
	assert_eq!(compaction.prompt_tokens, Some(PromptTokens::new(300)));
	assert_eq!(compaction.cost_usd, Some(CostUsd::try_new(0.02)?));
	Ok(())
}
