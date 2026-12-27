// Regression tests for the per-user scoping of the provider-key store (the
// deployment surface the pentest report suspected of being global). Every
// query must filter by the caller's user id; a foreign user never sees or
// mutates another user's entry.
use crate::{
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::providers::keys as providers,
		models::{
			auth::UserId,
			filesystem::SafePath,
			providers::keys::{ProviderApiKey, ProviderId},
		},
	},
	repository::db::Database,
	utils::{TestDir, seed_user},
};
use uuid::Uuid;

fn test_db() -> (Database, TestDir) {
	let dir = TestDir::named(&format!("frammy-provider-keys-test-{}", Uuid::new_v4())).unwrap();
	let db = Database::open(
		&SafePath::new(&format!("{}/{STORE_DB_FILE}", dir.path_str())).unwrap(),
		&SafePath::new(&format!("{}/{STORE_KEY_FILE}", dir.path_str())).unwrap(),
	)
	.unwrap();
	(db, dir)
}

fn user() -> UserId {
	Uuid::new_v4().into()
}

fn provider(id: &str) -> ProviderId {
	ProviderId::try_new(id).unwrap()
}

#[test]
fn keys_are_isolated_per_user() -> crate::Result<()> {
	let (db, _dir) = test_db();
	let (user_a, user_b) = (seed_user(&db, user()), seed_user(&db, user()));
	let openai = provider("openai");

	providers::set_key(&db, user_a, &openai, &ProviderApiKey::new("sk-a".into()))?;

	// user_b's view is untouched: no presence, no key, delete is a miss
	assert!(providers::key_status(&db, user_b)?.is_empty());
	assert!(providers::load_key(&db, user_b, &openai).is_err());
	assert!(providers::delete_key(&db, user_b, &openai).is_err());

	// user_b's failed delete did not remove user_a's entry
	let status = providers::key_status(&db, user_a)?;
	assert_eq!(status.len(), 1);
	assert_eq!(status[0].provider, openai);
	assert_eq!(&*providers::load_key(&db, user_a, &openai)?, "sk-a");
	Ok(())
}

#[test]
fn same_provider_key_is_independent_between_users() -> crate::Result<()> {
	let (db, _dir) = test_db();
	let (user_a, user_b) = (seed_user(&db, user()), seed_user(&db, user()));
	let openai = provider("openai");

	providers::set_key(&db, user_a, &openai, &ProviderApiKey::new("sk-a".into()))?;
	providers::set_key(&db, user_b, &openai, &ProviderApiKey::new("sk-b".into()))?;

	assert_eq!(&*providers::load_key(&db, user_a, &openai)?, "sk-a");
	assert_eq!(&*providers::load_key(&db, user_b, &openai)?, "sk-b");

	// overwriting one user's key leaves the other's intact
	providers::set_key(&db, user_a, &openai, &ProviderApiKey::new("sk-a2".into()))?;
	assert_eq!(&*providers::load_key(&db, user_b, &openai)?, "sk-b");

	// deleting one user's key leaves the other's intact
	providers::delete_key(&db, user_a, &openai)?;
	assert_eq!(&*providers::load_key(&db, user_b, &openai)?, "sk-b");
	Ok(())
}
