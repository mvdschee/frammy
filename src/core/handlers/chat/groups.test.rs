use super::{create_group, delete_group, list_groups, load_owned_group, update_group};
use crate::{
	Error, Result,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::chat::conversations::{create_conversation, list_conversations},
		models::{
			auth::UserId,
			chat::{
				conversations::{Container, CreateConversationPayload},
				groups::{CreateGroupPayload, GroupName, UpdateGroupPayload},
			},
			filesystem::SafePath,
			providers::keys::ProviderId,
			settings::AllowedModel,
		},
	},
	repository::db::Database,
	utils::{TestDir, seed_openrouter_settings, seed_user},
};

fn open_db(name: &str) -> Result<(Database, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	seed_openrouter_settings(&db)?;
	Ok((db, dir))
}

fn create_payload(name: &str) -> Result<CreateGroupPayload> {
	Ok(CreateGroupPayload {
		name: GroupName::try_new(name)?,
	})
}

#[test]
fn groups_round_trip_and_rename() -> Result<()> {
	let (db, _dir) = open_db("frammy-groups-test-crud")?;
	let user = seed_user(&db, UserId::new());

	let created = create_group(&db, user, create_payload("  SON  ")?)?;
	assert_eq!(created.name.to_string(), "SON");
	assert_eq!(list_groups(&db, user)?.len(), 1);

	let renamed = update_group(
		&db,
		user,
		created.id,
		UpdateGroupPayload {
			name: GroupName::try_new("SON work")?,
		},
	)?;
	assert_eq!(renamed.name.to_string(), "SON work");
	assert_eq!(load_owned_group(&db, user, created.id)?.name.to_string(), "SON work");

	// another user's group reads as not found and is never listed
	let other = seed_user(&db, UserId::new());
	assert!(list_groups(&db, other)?.is_empty());
	assert!(matches!(load_owned_group(&db, other, created.id), Err(Error::NotFound(_))));
	assert!(matches!(
		update_group(
			&db,
			other,
			created.id,
			UpdateGroupPayload {
				name: GroupName::try_new("Stolen")?,
			},
		),
		Err(Error::NotFound(_))
	));
	assert!(delete_group(&db, other, created.id).is_err());
	assert_eq!(list_groups(&db, user)?.len(), 1);
	Ok(())
}

#[test]
fn deleting_a_group_unlinks_its_chats() -> Result<()> {
	let (db, _dir) = open_db("frammy-groups-test-delete")?;
	let user = seed_user(&db, UserId::new());
	let group = create_group(&db, user, create_payload("SON")?)?;

	let conversation = create_conversation(
		&db,
		user,
		CreateConversationPayload {
			title: None,
			private: None,
			provider: ProviderId::try_new("openrouter")?,
			model: AllowedModel::try_new("openai/gpt-4o-mini")?,
			effort: None,
			artifact_id: None,
			container: Some(Container::Group(group.id)),
		},
	)?;
	assert_eq!(conversation.container, Container::Group(group.id));

	delete_group(&db, user, group.id)?;
	let listed = list_conversations(&db, user)?;
	assert_eq!(listed.len(), 1);
	assert_eq!(listed[0].container, Container::Unfiled);
	assert!(list_groups(&db, user)?.is_empty());
	Ok(())
}
