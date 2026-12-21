use crate::{
	core::{
		handlers::{providers::keys as core_providers, usage as core_usage},
		models::{
			auth::Claims,
			providers::keys::ProviderId,
			settings::AllowedModel,
			usage::{Months, PricingPayload},
		},
	},
	services::{
		providers::{self, Provider as _},
		web::{HttpServerState, extractors::AppJson, middleware::map_error},
	},
};
use axum::{
	Extension, Json,
	extract::{Path, Query, State},
	response::{IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct UsageQuery {
	/// How many months back to include (default 6, clamped by `Months`).
	pub months: Option<u32>,
}

/// GET /api/v1/usage — the caller's own per-month × provider token and cost
/// totals, computed from the assistant rows that carry usage.
pub async fn get_usage_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Query(query): Query<UsageQuery>,
) -> Response {
	tracing::trace!("GET /api/v1/usage");

	match core_usage::get_usage_report(&state.db, claims.sub, query.months.map(Months::new)) {
		Ok(report) => Json(report).into_response(),
		Err(e) => map_error(e),
	}
}

// --- Admin model pricing ---

/// GET /api/v1/admin/pricing — every seeded and manual rate row.
pub async fn list_pricing_handler(State(state): State<HttpServerState>) -> Response {
	tracing::trace!("GET /api/v1/admin/pricing");

	match core_usage::list_pricing(&state.db) {
		Ok(entries) => Json(entries).into_response(),
		Err(e) => map_error(e),
	}
}

/// PUT /api/v1/admin/pricing — upsert one model's rates as a manual override.
pub async fn set_pricing_handler(
	State(state): State<HttpServerState>,
	AppJson(payload): AppJson<PricingPayload>,
) -> Response {
	tracing::trace!("PUT /api/v1/admin/pricing");

	match core_usage::set_pricing(&state.db, &payload) {
		Ok(entry) => Json(entry).into_response(),
		Err(e) => map_error(e),
	}
}

/// DELETE /api/v1/admin/pricing/{provider}/{*model} — remove one row.
pub async fn delete_pricing_handler(
	State(state): State<HttpServerState>,
	Path((provider, model)): Path<(ProviderId, String)>,
) -> Response {
	tracing::trace!("DELETE /api/v1/admin/pricing/{provider}/{model}");

	let model = match AllowedModel::try_new(&model) {
		Ok(model) => model,
		Err(e) => return map_error(e),
	};
	match core_usage::delete_pricing(&state.db, &provider, &model) {
		Ok(()) => axum::http::StatusCode::OK.into_response(),
		Err(e) => map_error(e),
	}
}

// --- Account totals ---

/// GET /api/v1/providers/{provider}/account-usage — the provider's current
/// account spend for the caller's stored key; `null` when it has no such
/// endpoint.
pub async fn account_usage_handler(
	State(state): State<HttpServerState>,
	Extension(claims): Extension<Claims>,
	Path(provider): Path<ProviderId>,
) -> Response {
	tracing::trace!("GET /api/v1/providers/{provider}/account-usage");

	let api_key = match core_providers::load_key_or_empty(&state.db, claims.sub, &provider) {
		Ok(api_key) => api_key,
		Err(e) => return map_error(e),
	};
	let registered = match providers::RegisteredProvider::for_id(
		&provider,
		&api_key,
		state.local_models_url.as_ref(),
	) {
		Ok(registered) => registered,
		Err(e) => return map_error(e),
	};
	match registered.account_usage(&api_key).await {
		Ok(usage) => Json(usage).into_response(),
		Err(e) => map_error(e),
	}
}
