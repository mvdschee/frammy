use crate::{
	Error, Result, core::models::providers::ProviderId, core::models::settings::AllowedModel,
};

/// One `model_verifications` row: the outcome of the admin's minimal test
/// request for an allowed model. `status` is `ok`, `zdr` (no zero-retention
/// endpoints) or `error`; `detail` carries the provider message on failure.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ModelVerification {
	pub provider: ProviderId,
	pub model: AllowedModel,
	pub status: String,
	pub detail: Option<String>,
	pub verified_at: String,
}

impl TryFrom<&rusqlite::Row<'_>> for ModelVerification {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(ModelVerification {
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
			status: row.get("status")?,
			detail: row.get("detail")?,
			verified_at: row.get("verified_at")?,
		})
	}
}
