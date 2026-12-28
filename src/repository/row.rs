//! Row decoding helpers: the shared cell decoders for `TryFrom<&Row>` impls.

use crate::{Error, Result};
use chrono::{DateTime, Utc};
use uuid::Uuid;

pub(crate) fn row_datetime(row: &rusqlite::Row<'_>, col: &str) -> Result<DateTime<Utc>> {
	DateTime::parse_from_rfc3339(row.get::<_, String>(col)?.as_str())
		.map(|dt| dt.with_timezone(&Utc))
		.map_err(|e| Error::Database(format!("invalid timestamp in column `{col}`: {e}")))
}

/// Nullable timestamp column: NULL decodes to `None`, a value must parse.
pub(crate) fn row_datetime_opt(
	row: &rusqlite::Row<'_>,
	col: &str,
) -> Result<Option<DateTime<Utc>>> {
	row.get::<_, Option<String>>(col)?
		.map(|value| {
			DateTime::parse_from_rfc3339(value.as_str())
				.map(|dt| dt.with_timezone(&Utc))
				.map_err(|e| Error::Database(format!("invalid timestamp in column `{col}`: {e}")))
		})
		.transpose()
}

pub(crate) fn row_uuid(row: &rusqlite::Row<'_>, col: &str) -> Result<Uuid> {
	Uuid::parse_str(row.get::<_, String>(col)?.as_str())
		.map_err(|e| Error::Database(format!("invalid uuid in column `{col}`: {e}")))
}

/// Nullable uuid column: NULL decodes to `None`, a value must parse.
pub(crate) fn row_uuid_opt(row: &rusqlite::Row<'_>, col: &str) -> Result<Option<Uuid>> {
	row.get::<_, Option<String>>(col)?
		.map(|value| Uuid::parse_str(&value))
		.transpose()
		.map_err(|e| Error::Database(format!("invalid uuid in column `{col}`: {e}")))
}
