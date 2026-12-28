use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		providers::keys::ProviderId,
		settings::AllowedModel,
		usage::{
			ActiveMonths, CacheReadRate, CacheWriteRate, CachedTokens, CompletionRate,
			CompletionTokens, CostUsd, EstimatedCost, ManualPricing, Months, PricingEntry,
			PricingPayload, PromptRate, PromptTokens, TaskType, UsageAggregateRow, UsageMonth,
			UsageMonthProvider, UsageMonthTask, UsageProviderTotal, UsageReport,
			UsageTaskAggregateRow, UsageTaskMonth,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
	services::providers::{self, Usage},
};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use rusqlite::params_from_iter;
use uuid::Uuid;

const TOKENS_PER_MILLION: f64 = 1_000_000.0;

pub fn get_usage_report(
	db: &Database,
	user_id: UserId,
	months: Option<Months>,
) -> Result<UsageReport> {
	let months = months.unwrap_or_else(|| Months::new(Months::DEFAULT));
	let cutoff = month_window_start(Utc::now(), months.value());
	let rows: Vec<UsageAggregateRow> = db.get_records(
		schemas::USAGE_MONTHLY_BY_PROVIDER,
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(cutoff.to_rfc3339())],
	)?;
	let task_rows: Vec<UsageTaskAggregateRow> = db.get_records(
		schemas::USAGE_MONTHLY_BY_TASK,
		// the task query groups by the 'YYYY-MM' key itself, so the window
		// filter compares month keys, not timestamps
		vec![DbValue::Text(user_id.to_string()), DbValue::Text(month_key(cutoff))],
	)?;
	Ok(build_report(rows, task_rows))
}

/// The `YYYY-MM` key of a window-start timestamp (the task query's filter).
fn month_key(start: DateTime<Utc>) -> String {
	format!("{:04}-{:02}", start.year(), start.month())
}

/// First day (UTC) of the oldest month in a window of `months` including the
/// current month.
fn month_window_start(now: DateTime<Utc>, months: u32) -> DateTime<Utc> {
	let total = now.year() * 12 + now.month0() as i32 - (i32::try_from(months).unwrap_or(1) - 1);
	let year = total.div_euclid(12);
	let month = total.rem_euclid(12) as u32 + 1;
	NaiveDate::from_ymd_opt(year, month, 1)
		.and_then(|date| date.and_hms_opt(0, 0, 0))
		.map(|date| date.and_utc())
		.unwrap_or(now)
}

fn build_report(
	rows: Vec<UsageAggregateRow>,
	task_rows: Vec<UsageTaskAggregateRow>,
) -> UsageReport {
	let mut months: Vec<UsageMonth> = Vec::new();
	let mut totals: Vec<ProviderAccum> = Vec::new();

	for row in rows {
		let estimated = EstimatedCost::new(row.cost_usd.is_some() && !row.provider.reports_cost());
		let provider = UsageMonthProvider {
			provider: row.provider.clone(),
			prompt_tokens: row.prompt_tokens,
			completion_tokens: row.completion_tokens,
			cached_tokens: row.cached_tokens,
			cost_usd: row.cost_usd,
			estimated,
		};
		match months.last_mut() {
			Some(month) if month.month == row.month => month.providers.push(provider),
			_ => months.push(UsageMonth {
				month: row.month,
				providers: vec![provider],
			}),
		}

		let index = match totals.iter().position(|t| t.provider == row.provider) {
			Some(index) => index,
			None => {
				totals.push(ProviderAccum::new(row.provider.clone()));
				totals.len() - 1
			},
		};
		let entry = &mut totals[index];
		entry.months = ActiveMonths::new(entry.months.value() + 1);
		add_prompt_tokens(&mut entry.prompt_tokens, row.prompt_tokens);
		add_completion_tokens(&mut entry.completion_tokens, row.completion_tokens);
		add_cached_tokens(&mut entry.cached_tokens, row.cached_tokens);
		add_cost(&mut entry.cost_usd, row.cost_usd);
	}

	let providers = totals
		.into_iter()
		.map(|accum| {
			let estimated =
				EstimatedCost::new(accum.cost_usd.is_some() && !accum.provider.reports_cost());
			UsageProviderTotal {
				provider: accum.provider,
				months: accum.months,
				prompt_tokens: accum.prompt_tokens,
				completion_tokens: accum.completion_tokens,
				cached_tokens: accum.cached_tokens,
				cost_usd: accum.cost_usd,
				estimated,
			}
		})
		.collect();

	UsageReport {
		months,
		task_months: build_task_months(task_rows),
		providers,
	}
}

/// The month × task-type grouping: where the tokens went. Chat usage rides
/// on `messages` rows; every background task on the `usage_events` ledger.
fn build_task_months(rows: Vec<UsageTaskAggregateRow>) -> Vec<UsageTaskMonth> {
	let mut months: Vec<UsageTaskMonth> = Vec::new();
	for row in rows {
		let task = UsageMonthTask {
			task_type: row.task_type,
			prompt_tokens: row.prompt_tokens,
			completion_tokens: row.completion_tokens,
			cached_tokens: row.cached_tokens,
			cost_usd: row.cost_usd,
		};
		match months.last_mut() {
			Some(month) if month.month == row.month => month.tasks.push(task),
			_ => months.push(UsageTaskMonth {
				month: row.month,
				tasks: vec![task],
			}),
		}
	}
	months
}

/// Records one background-task call's usage in the `usage_events` ledger:
/// tokens as reported, cost via [`resolve_cost`], tagged with what the call
/// was for. A stream that carried no usage object records nothing (the
/// failed-round rule of docs/usage-accounting.md).
pub fn record_task_usage(
	db: &Database,
	user_id: UserId,
	provider: &ProviderId,
	model: &AllowedModel,
	task_type: TaskType,
	usage: &Usage,
) -> Result<()> {
	let cost = resolve_cost(db, provider, model, usage)?;
	db.execute(
		schemas::USAGE_EVENTS_INSERT,
		vec![
			DbValue::Text(Uuid::new_v4().to_string()),
			DbValue::Text(user_id.to_string()),
			DbValue::Text(provider.to_string()),
			DbValue::Text(model.to_string()),
			DbValue::Text(task_type.as_str().to_string()),
			DbValue::from_option_integer(Some(usage.prompt_tokens.value() as i64)),
			DbValue::from_option_integer(Some(usage.completion_tokens.value() as i64)),
			DbValue::from_option_integer(usage.cached_tokens.map(|tokens| tokens.value() as i64)),
			DbValue::from_option_real(cost.map(CostUsd::value)),
			DbValue::Text(Utc::now().to_rfc3339()),
		],
	)?;
	Ok(())
}

struct ProviderAccum {
	provider: ProviderId,
	months: ActiveMonths,
	prompt_tokens: Option<PromptTokens>,
	completion_tokens: Option<CompletionTokens>,
	cached_tokens: Option<CachedTokens>,
	cost_usd: Option<CostUsd>,
}

impl ProviderAccum {
	fn new(provider: ProviderId) -> Self {
		Self {
			provider,
			months: ActiveMonths::new(0),
			prompt_tokens: None,
			completion_tokens: None,
			cached_tokens: None,
			cost_usd: None,
		}
	}
}

fn add_prompt_tokens(total: &mut Option<PromptTokens>, value: Option<PromptTokens>) {
	if let Some(value) = value {
		let sum = total.map_or(0, PromptTokens::value).saturating_add(value.value());
		*total = Some(PromptTokens::new(sum));
	}
}

fn add_completion_tokens(total: &mut Option<CompletionTokens>, value: Option<CompletionTokens>) {
	if let Some(value) = value {
		let sum = total.map_or(0, CompletionTokens::value).saturating_add(value.value());
		*total = Some(CompletionTokens::new(sum));
	}
}

fn add_cached_tokens(total: &mut Option<CachedTokens>, value: Option<CachedTokens>) {
	if let Some(value) = value {
		let sum = total.map_or(0, CachedTokens::value).saturating_add(value.value());
		*total = Some(CachedTokens::new(sum));
	}
}

fn add_cost(total: &mut Option<CostUsd>, value: Option<CostUsd>) {
	if let Some(value) = value {
		let sum = total.map_or(0.0, CostUsd::value) + value.value();
		if let Ok(cost) = CostUsd::try_new(sum) {
			*total = Some(cost);
		}
	}
}

// --- Pricing ---

pub fn list_pricing(db: &Database) -> Result<Vec<PricingEntry>> {
	db.get_records(schemas::MODEL_PRICING_LIST, vec![])
}

/// Admin override: upserts the row and marks it manual so seeds never clobber
/// it.
pub fn set_pricing(db: &Database, payload: &PricingPayload) -> Result<PricingEntry> {
	let updated_at = Utc::now();

	db.execute(
		schemas::MODEL_PRICING_UPSERT_MANUAL,
		vec![
			DbValue::Text(payload.provider.to_string()),
			DbValue::Text(payload.model.to_string()),
			DbValue::from_option_real(payload.prompt.map(PromptRate::value)),
			DbValue::from_option_real(payload.completion.map(CompletionRate::value)),
			DbValue::from_option_real(payload.cache_read.map(CacheReadRate::value)),
			DbValue::from_option_real(payload.cache_write.map(CacheWriteRate::value)),
			DbValue::Text(updated_at.to_rfc3339()),
		],
	)?;

	Ok(PricingEntry {
		provider: payload.provider.clone(),
		model: payload.model.clone(),
		prompt: payload.prompt,
		completion: payload.completion,
		cache_read: payload.cache_read,
		cache_write: payload.cache_write,
		manual: ManualPricing::new(true),
		updated_at,
	})
}

pub fn delete_pricing(db: &Database, provider: &ProviderId, model: &AllowedModel) -> Result<()> {
	let deleted = db.execute(
		schemas::MODEL_PRICING_DELETE,
		vec![DbValue::Text(provider.to_string()), DbValue::Text(model.to_string())],
	)?;

	if deleted == 0 {
		return Err(Error::NotFound("pricing entry not found".to_string()));
	}

	Ok(())
}

/// Writes the rates a model refresh carried into the table for the provider's
/// selected models only, in one immediate transaction. Seeded rows never
/// overwrite manual overrides (the SQL clause affects 0 rows for those).
pub fn seed_pricing(
	db: &Database,
	provider: &ProviderId,
	models: &[providers::ModelInfo],
	selected: &[AllowedModel],
) -> Result<()> {
	let updated_at = Utc::now().to_rfc3339();

	// Validate every model and rate before starting the transaction, so one
	// invalid entry never leaves earlier writes behind.
	let mut rows = Vec::new();
	for model in models {
		if !selected.iter().any(|allowed| allowed.as_str() == model.id) {
			continue;
		}

		let Some(pricing) = &model.pricing else {
			continue;
		};

		let model_id = AllowedModel::try_new(&model.id)?;
		let prompt = PromptRate::try_new(pricing.prompt)?;
		let completion = CompletionRate::try_new(pricing.completion)?;
		let cache_read = pricing.cache_read.map(CacheReadRate::try_new).transpose()?;
		let cache_write = pricing.cache_write.map(CacheWriteRate::try_new).transpose()?;
		rows.push((model_id, prompt, completion, cache_read, cache_write));
	}

	db.with_immediate_transaction(|tx| {
		for (model_id, prompt, completion, cache_read, cache_write) in rows {
			tx.execute(
				schemas::MODEL_PRICING_SEED,
				params_from_iter(vec![
					DbValue::Text(provider.to_string()),
					DbValue::Text(model_id.to_string()),
					DbValue::from_option_real(Some(prompt.value())),
					DbValue::from_option_real(Some(completion.value())),
					DbValue::from_option_real(cache_read.map(CacheReadRate::value)),
					DbValue::from_option_real(cache_write.map(CacheWriteRate::value)),
					DbValue::Text(updated_at.clone()),
				]),
			)?;
		}
		Ok(())
	})
}

/// USD for a round, frozen at save time: a provider-reported cost wins; with
/// no reported cost the admin/seeded rates compute it; with neither the cost
/// stays `None`.
pub fn resolve_cost(
	db: &Database,
	provider: &ProviderId,
	model: &AllowedModel,
	usage: &Usage,
) -> Result<Option<CostUsd>> {
	if let Some(cost) = usage.cost {
		return Ok(Some(cost));
	}
	let Some(entry) = db.get_record::<PricingEntry>(
		schemas::MODEL_PRICING_FIND,
		vec![DbValue::Text(provider.to_string()), DbValue::Text(model.to_string())],
	)?
	else {
		return Ok(None);
	};
	Ok(compute_cost(&entry, usage))
}

/// `prompt·prompt_rate + completion·completion_rate + cached·cache_rate`, USD
/// per 1M tokens. Needs prompt and completion rates; a missing cache rate
/// contributes nothing.
fn compute_cost(entry: &PricingEntry, usage: &Usage) -> Option<CostUsd> {
	let prompt_rate = entry.prompt?.value();
	let completion_rate = entry.completion?.value();
	let cache_rate = entry.cache_read.map_or(0.0, CacheReadRate::value);
	let prompt_tokens = usage.prompt_tokens.value() as f64;
	let completion_tokens = usage.completion_tokens.value() as f64;
	let cached_tokens = usage.cached_tokens.map_or(0.0, |tokens| tokens.value() as f64);
	let cost = (prompt_tokens * prompt_rate
		+ completion_tokens * completion_rate
		+ cached_tokens * cache_rate)
		/ TOKENS_PER_MILLION;
	CostUsd::try_new(cost).ok()
}

#[cfg(test)]
#[path = "usage.test.rs"]
mod tests;
