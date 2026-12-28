//! Model verification: the verification results and status types.

use crate::{
	Error, Result,
	core::models::{providers::keys::ProviderId, settings::AllowedModel},
	repository::row::row_datetime,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Outcome of one model's verification request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VerificationStatus {
	/// The model answered a minimal request.
	#[serde(rename = "ok")]
	Ok,
	/// The provider answered that no endpoint matches our data policy: the
	/// model cannot serve zero-retention traffic.
	#[serde(rename = "zdr")]
	ZdrUnsupported,
	/// The request failed; `ModelVerification::detail` carries a generic safe
	/// message (never raw provider text).
	#[serde(rename = "error")]
	Error,
}

impl VerificationStatus {
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Ok => "ok",
			Self::ZdrUnsupported => "zdr",
			Self::Error => "error",
		}
	}
}

impl std::str::FromStr for VerificationStatus {
	type Err = Error;

	fn from_str(s: &str) -> Result<Self> {
		match s {
			"ok" => Ok(Self::Ok),
			"zdr" => Ok(Self::ZdrUnsupported),
			"error" => Ok(Self::Error),
			other => Err(Error::Database(format!("unknown verification status: {other}"))),
		}
	}
}

/// One `model_verifications` row: the outcome of the admin's minimal test
/// request for an allowed model.
#[derive(Debug, Clone, Serialize)]
pub struct ModelVerification {
	pub provider: ProviderId,
	pub model: AllowedModel,
	pub status: VerificationStatus,
	/// A generic safe failure message on `Error`; raw provider bodies and
	/// diagnostics are never stored here.
	pub detail: Option<String>,
	pub verified_at: DateTime<Utc>,
}

impl ModelVerification {
	/// One outcome, stamped with the verification time.
	pub fn new(
		provider: &ProviderId,
		model: AllowedModel,
		status: VerificationStatus,
		detail: Option<String>,
	) -> Self {
		Self {
			provider: provider.clone(),
			model,
			status,
			detail,
			verified_at: Utc::now(),
		}
	}
}

impl TryFrom<&rusqlite::Row<'_>> for ModelVerification {
	type Error = Error;

	fn try_from(row: &rusqlite::Row<'_>) -> Result<Self> {
		Ok(ModelVerification {
			provider: ProviderId::try_new(&row.get::<_, String>("provider")?)?,
			model: AllowedModel::try_new(&row.get::<_, String>("model")?)?,
			status: row.get::<_, String>("status")?.parse()?,
			detail: row.get("detail")?,
			verified_at: row_datetime(row, "verified_at")?,
		})
	}
}
