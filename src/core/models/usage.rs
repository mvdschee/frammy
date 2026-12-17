use crate::{
	Error, Result,
	core::models::{auth::row_datetime, providers::ProviderId, settings::AllowedModel},
	newtype,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// --- Usage value types ---
//
// Distinct newtypes per semantic quantity: prompt, completion and cached
// tokens; per-field pricing rates; account amounts; and the booleans that
// describe a cost's origin. A raw number can never be passed in another
// field's place.

newtype!(
	/// Prompt (input) tokens reported for one request or summed over a window.
	PromptTokens(u64),
	derive(Serialize, Deserialize, Copy, Eq, Hash)
);

impl PromptTokens {
	pub const fn new(value: u64) -> Self {
		Self(value)
	}

	pub const fn value(self) -> u64 {
		self.0
	}
}

newtype!(
	/// Completion (output) tokens reported for one request or summed.
	CompletionTokens(u64),
	derive(Serialize, Deserialize, Copy, Eq, Hash)
);

impl CompletionTokens {
	pub const fn new(value: u64) -> Self {
		Self(value)
	}

	pub const fn value(self) -> u64 {
		self.0
	}
}

newtype!(
	/// Prompt tokens served from the provider's cache.
	CachedTokens(u64),
	derive(Serialize, Deserialize, Copy, Eq, Hash)
);

impl CachedTokens {
	pub const fn new(value: u64) -> Self {
		Self(value)
	}

	pub const fn value(self) -> u64 {
		self.0
	}
}

newtype!(
	/// Calendar month key, `YYYY-MM`.
	YearMonth(String),
	derive(Eq, Hash, Serialize)
);

impl YearMonth {
	pub fn try_new(s: &str) -> Result<Self> {
		let bytes = s.as_bytes();
		let valid = bytes.len() == 7
			&& bytes[4] == b'-'
			&& bytes[..4].iter().all(u8::is_ascii_digit)
			&& bytes[5..].iter().all(u8::is_ascii_digit)
			&& s[5..].parse::<u32>().is_ok_and(|month| (1..=12).contains(&month));
		if !valid {
			return Err(Error::Database(format!("invalid year-month: {s}")));
		}
		Ok(Self(s.to_string()))
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}
}

newtype!(
	/// Months with activity for one provider over the requested window.
	ActiveMonths(u32),
	derive(Serialize, Deserialize, Copy, Eq, Hash)
);

impl ActiveMonths {
	pub const fn new(value: u32) -> Self {
		Self(value)
	}

	pub const fn value(self) -> u32 {
		self.0
	}
}

newtype!(
	/// How many months back the usage report covers. Construction clamps:
	/// zero collapses to one month, anything past the bound to the bound.
	Months(u32),
	derive(Serialize, Copy, Eq, Hash)
);

impl Months {
	/// The widest window the report supports.
	pub const MAX: u32 = 60;

	/// The report's default window when the caller sends no `months`.
	pub const DEFAULT: u32 = 6;

	pub fn new(value: u32) -> Self {
		Self(value.clamp(1, Self::MAX))
	}

	pub const fn value(self) -> u32 {
		self.0
	}
}

/// Defines a validated non-negative finite USD amount (cost, rate per 1M
/// tokens, or account total).
macro_rules! usd_newtype {
	($(#[$meta:meta])* $name:ident) => {
		newtype!($(#[$meta])* $name(f64), derive(Serialize, Copy));

		impl $name {
			pub fn try_new(value: f64) -> Result<Self> {
				if !value.is_finite() || value < 0.0 {
					return Err(Error::Chat(format!(
						"{} must be a non-negative finite USD amount",
						stringify!($name)
					)));
				}
				Ok(Self(value))
			}

			pub const fn value(self) -> f64 {
				self.0
			}
		}

		impl<'de> Deserialize<'de> for $name {
			fn deserialize<D: serde::Deserializer<'de>>(
				deserializer: D,
			) -> std::result::Result<Self, D::Error> {
				let value = f64::deserialize(deserializer)?;
				Self::try_new(value).map_err(serde::de::Error::custom)
			}
		}
	};
}

usd_newtype!(
	/// USD per 1M prompt tokens.
	PromptRate
);
usd_newtype!(
	/// USD per 1M completion tokens.
	CompletionRate
);
usd_newtype!(
	/// USD per 1M cached-read prompt tokens.
	CacheReadRate
);
usd_newtype!(
	/// USD per 1M cache-write tokens.
	CacheWriteRate
);
usd_newtype!(
	/// USD cost for one request, as reported or computed at save time.
	CostUsd
);
usd_newtype!(
	/// Current account balance in USD.
	AccountBalance
);
usd_newtype!(
	/// Total spend on the account in USD.
	SpentTotal
);
usd_newtype!(
	/// Spend for the current rolling month in USD.
	SpentMonth
);
usd_newtype!(
	/// Spend limit on the account in USD.
	SpendLimit
);

newtype!(
	/// True when a pricing row was saved by an admin rather than seeded.
	ManualPricing(bool),
	derive(Serialize, Deserialize, Copy, Eq)
);

impl ManualPricing {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn value(self) -> bool {
		self.0
	}
}

newtype!(
	/// True when a present cost was computed locally from the pricing table
	/// rather than reported by the provider.
	EstimatedCost(bool),
	derive(Serialize, Deserialize, Copy, Eq)
);

impl EstimatedCost {
	pub const fn new(value: bool) -> Self {
		Self(value)
	}

	pub const fn value(self) -> bool {
		self.0
	}
}

/// One `model_pricing` row: USD per 1M tokens. Rates are optional per model;
/// `manual` marks an admin override that model refreshes never clobber.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PricingEntry {
	pub provider: ProviderId,
	pub model: AllowedModel,
	pub prompt: Option<PromptRate>,
	pub completion: Option<CompletionRate>,
	pub cache_read: Option<CacheReadRate>,
	pub cache_write: Option<CacheWriteRate>,
	pub manual: ManualPricing,
	pub updated_at: DateTime<Utc>,
}

/// Admin pricing write payload: upserts the row and marks it manual.
#[derive(Debug, Clone, Deserialize)]
pub struct PricingPayload {
	pub provider: ProviderId,
	pub model: AllowedModel,
	pub prompt: Option<PromptRate>,
	pub completion: Option<CompletionRate>,
	pub cache_read: Option<CacheReadRate>,
	pub cache_write: Option<CacheWriteRate>,
}

impl TryFrom<&rusqlite::Row<'_>> for PricingEntry {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(PricingEntry {
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
			prompt: row.get::<_, Option<f64>>("prompt")?.map(PromptRate::try_new).transpose()?,
			completion: row
				.get::<_, Option<f64>>("completion")?
				.map(CompletionRate::try_new)
				.transpose()?,
			cache_read: row
				.get::<_, Option<f64>>("cache_read")?
				.map(CacheReadRate::try_new)
				.transpose()?,
			cache_write: row
				.get::<_, Option<f64>>("cache_write")?
				.map(CacheWriteRate::try_new)
				.transpose()?,
			manual: ManualPricing::new(row.get::<_, i64>("manual")? != 0),
			updated_at: row_datetime(row, "updated_at")?,
		})
	}
}

/// One aggregated `month × provider` row from the usage query.
#[derive(Debug, Clone)]
pub struct UsageAggregateRow {
	pub month: YearMonth,
	pub provider: ProviderId,
	pub prompt_tokens: Option<PromptTokens>,
	pub completion_tokens: Option<CompletionTokens>,
	pub cached_tokens: Option<CachedTokens>,
	pub cost_usd: Option<CostUsd>,
}

fn optional_token_sum(value: Option<i64>) -> Option<u64> {
	value.map(|v| v.max(0) as u64)
}

impl TryFrom<&rusqlite::Row<'_>> for UsageAggregateRow {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(UsageAggregateRow {
			month: YearMonth::try_new(&row.get::<_, String>("month")?)?,
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			prompt_tokens: optional_token_sum(row.get("prompt_tokens")?).map(PromptTokens::new),
			completion_tokens: optional_token_sum(row.get("completion_tokens")?)
				.map(CompletionTokens::new),
			cached_tokens: optional_token_sum(row.get("cached_tokens")?).map(CachedTokens::new),
			cost_usd: row.get::<_, Option<f64>>("cost_usd")?.map(CostUsd::try_new).transpose()?,
		})
	}
}

/// One provider's totals in one month, as returned by GET /usage.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageMonthProvider {
	pub provider: ProviderId,
	pub prompt_tokens: Option<PromptTokens>,
	pub completion_tokens: Option<CompletionTokens>,
	pub cached_tokens: Option<CachedTokens>,
	pub cost_usd: Option<CostUsd>,
	/// True when a present cost was computed locally from the admin pricing
	/// table rather than reported by the provider.
	pub estimated: EstimatedCost,
}

/// One month's activity across providers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageMonth {
	pub month: YearMonth,
	pub providers: Vec<UsageMonthProvider>,
}

/// Per-provider totals over the whole requested window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageProviderTotal {
	pub provider: ProviderId,
	/// Months with activity for this provider.
	pub months: ActiveMonths,
	pub prompt_tokens: Option<PromptTokens>,
	pub completion_tokens: Option<CompletionTokens>,
	pub cached_tokens: Option<CachedTokens>,
	pub cost_usd: Option<CostUsd>,
	pub estimated: EstimatedCost,
}

/// The GET /usage response: month × provider rows plus per-provider totals.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageReport {
	pub months: Vec<UsageMonth>,
	pub providers: Vec<UsageProviderTotal>,
}
