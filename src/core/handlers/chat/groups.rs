//! Chat group store: named sidebar folders of chats. A group carries no
//! shared context or files — deleting one only unlinks its chats.

use crate::{
	Error, Result,
	core::models::{
		auth::UserId,
		chat::groups::{CreateGroupPayload, Group, GroupId, UpdateGroupPayload},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
};
use chrono::Utc;
use rusqlite::params_from_iter;

/// Creates a group for the account.
pub fn create_group(db: &Database, user_id: UserId, payload: CreateGroupPayload) -> Result<Group> {
	let group = Group::try_new(user_id, payload.name)?;
	db.execute(
		schemas::CHAT_GROUPS_INSERT,
		vec![
			DbValue::Text(group.id.to_string()),
			DbValue::Text(group.user_id.to_string()),
			DbValue::Text(group.name.to_string()),
			DbValue::Text(group.created_at.to_rfc3339()),
			DbValue::Text(group.updated_at.to_rfc3339()),
		],
	)?;
	Ok(group)
}

/// The account's groups in creation order.
pub fn list_groups(db: &Database, user_id: UserId) -> Result<Vec<Group>> {
	db.get_records(schemas::CHAT_GROUPS_LIST_BY_USER, vec![DbValue::Text(user_id.to_string())])
}

/// One group with the ownership check: another user's or unknown group reads
/// as not found (no existence leak). Also used by the conversation handlers
/// so a chat can only be filed in the caller's own group.
pub(crate) fn load_owned_group(db: &Database, user_id: UserId, group_id: GroupId) -> Result<Group> {
	let group: Option<Group> =
		db.get_record(schemas::CHAT_GROUPS_FIND_BY_ID, vec![DbValue::Text(group_id.to_string())])?;

	match group {
		Some(g) if g.user_id == user_id => Ok(g),
		_ => Err(Error::NotFound("group not found".to_string())),
	}
}

/// Renames one owned group.
pub fn update_group(
	db: &Database,
	user_id: UserId,
	group_id: GroupId,
	payload: UpdateGroupPayload,
) -> Result<Group> {
	let mut group = load_owned_group(db, user_id, group_id)?;
	group.name = payload.name;
	group.updated_at = Utc::now();
	let updated = db.execute(
		schemas::CHAT_GROUPS_UPDATE,
		vec![
			DbValue::Text(group.id.to_string()),
			DbValue::Text(group.name.to_string()),
			DbValue::Text(group.updated_at.to_rfc3339()),
			DbValue::Text(user_id.to_string()),
		],
	)?;
	if updated != 1 {
		return Err(Error::NotFound("group not found".to_string()));
	}
	Ok(group)
}

/// Deletes one owned group and unlinks its chats (they stay, unfiled) in one
/// transaction.
pub fn delete_group(db: &Database, user_id: UserId, group_id: GroupId) -> Result<()> {
	load_owned_group(db, user_id, group_id)?;

	db.with_immediate_transaction(|tx| {
		tx.execute(
			schemas::CONVERSATIONS_UNLINK_GROUP,
			params_from_iter(vec![
				DbValue::Text(group_id.to_string()),
				DbValue::Text(user_id.to_string()),
			]),
		)?;
		let deleted = tx.execute(
			schemas::CHAT_GROUPS_DELETE,
			params_from_iter(vec![
				DbValue::Text(group_id.to_string()),
				DbValue::Text(user_id.to_string()),
			]),
		)?;
		if deleted != 1 {
			return Err(Error::NotFound("group not found".to_string()));
		}
		Ok(())
	})
}

#[cfg(test)]
#[path = "groups.test.rs"]
mod tests;
