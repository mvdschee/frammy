//! Purge: the trash grace period. Removes conversations soft-deleted past
//! the window and memory files trashed past it, so deletes reclaim their
//! storage even when no undo followed.

use crate::{
	Result,
	core::{
		handlers::{chat::conversations as core_chat, memory::memories},
		models::{auth::UserRow, config::DataDir},
	},
	repository::{db::Database, schemas},
};
use chrono::{Duration, Utc};
use std::sync::Arc;

/// How long deleted data survives the 15-second undo window: the frontend
/// toast is the offer, this retention is the safety margin behind it.
const TRASH_RETENTION: Duration = Duration::hours(24);
/// One purge pass per hour; the retention is 24 hours, so the slack is fine.
pub const PURGE_TASK_INTERVAL_SECS: u64 = 60 * 60;

pub struct PurgeContext {
	pub db: Arc<Database>,
	pub data_dir: Arc<DataDir>,
}

/// One purge pass: expired conversation rows (messages and attachment rows
/// with them) and every account's expired memory trash.
pub async fn tick(ctx: PurgeContext) -> Result<()> {
	let cutoff = Utc::now() - TRASH_RETENTION;

	core_chat::purge_expired(&ctx.db, cutoff)?;

	let users: Vec<UserRow> = ctx.db.get_records(schemas::USERS_LIST_IDS, vec![])?;
	for user in users {
		if let Err(e) = memories::memories_dir(&ctx.data_dir, user.id)
			.and_then(|root| memories::purge_expired_trash(&root, cutoff))
		{
			tracing::warn!("memory trash purge (user {}): {e}", user.id);
		}
	}
	Ok(())
}
