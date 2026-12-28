//! Purge: the trash grace period. Removes conversations soft-deleted past the
//! window (with their workspace files), memory files trashed past it, and
//! uploaded-but-never-sent attachments, so deletes and abandoned uploads
//! reclaim their storage even when no undo followed.

use crate::{
	Result,
	core::{
		handlers::{
			chat::{attachments, conversations as core_chat},
			memory::memories,
			storage::UserStorage,
		},
		models::{auth::UserRow, chat::conversations::Conversation, config::DataDir},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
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
/// with them), every account's expired memory trash, and pending uploads that
/// were never sent.
pub async fn tick(ctx: PurgeContext) -> Result<()> {
	let cutoff = Utc::now() - TRASH_RETENTION;

	core_chat::purge_expired(&ctx.db, &ctx.data_dir, cutoff)?;

	let users: Vec<UserRow> = ctx.db.get_records(schemas::USERS_LIST_IDS, vec![])?;
	let mut pending_removed = 0usize;

	for user in users {
		if let Err(e) = UserStorage::for_user(&ctx.data_dir, user.id)
			.and_then(|storage| memories::purge_expired_trash(&storage, cutoff))
		{
			tracing::warn!("memory trash purge (user {}): {}", user.id, e.label());
		}

		let conversations: Vec<Conversation> = match ctx.db.get_records(
			schemas::CONVERSATIONS_LIST_BY_USER,
			vec![DbValue::Text(user.id.to_string())],
		) {
			Ok(list) => list,
			Err(e) => {
				tracing::warn!("pending attachment sweep (user {}): {}", user.id, e.label());
				continue;
			},
		};

		for conversation in conversations {
			match attachments::sweep_pending(&ctx.data_dir, user.id, conversation.id, cutoff) {
				Ok(removed) => pending_removed += removed,
				Err(e) => tracing::warn!(
					"pending attachment sweep (conversation {}): {}",
					conversation.id,
					e.label()
				),
			}
		}
	}
	if pending_removed > 0 {
		tracing::info!("purge: removed {pending_removed} unsent attachment(s)");
	}
	Ok(())
}
