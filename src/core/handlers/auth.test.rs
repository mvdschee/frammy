use super::*;
use crate::{
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::models::filesystem::SafePath,
	repository::db::Database,
	utils::{TestDir, seed_user},
};
use jsonwebtoken::{EncodingKey, Header, encode};
use uuid::Uuid;

fn open_store(name: &str) -> Result<(Database, JwtSecret, TestDir)> {
	let dir = TestDir::named(name)?;
	let db = Database::open(
		&SafePath::new(&format!("{}/{STORE_DB_FILE}", dir.path_str()))?,
		&SafePath::new(&format!("{}/{STORE_KEY_FILE}", dir.path_str()))?,
	)?;
	let secret = JwtSecret::try_new("s".repeat(64))?;
	Ok((db, secret, dir))
}

fn load_user(db: &Database, id: UserId) -> Result<User> {
	db.get_record::<User>(schemas::USERS_FIND_BY_ID, vec![DbValue::Text(id.to_string())])?
		.ok_or_else(|| Error::Auth("missing seeded user".to_string()))
}

fn bump_session_version(db: &Database, id: UserId) -> Result<()> {
	db.execute(
		"UPDATE users SET session_version = session_version + 1 WHERE id = ?1",
		vec![DbValue::Text(id.to_string())],
	)?;
	Ok(())
}

#[test]
fn access_tokens_require_a_live_allowlisted_session() -> Result<()> {
	let (db, secret, _dir) = open_store("frammy-auth-test-session-allowlist")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;

	let session = issue_tokens(&db, &user, &secret)?;
	let claims = verify_access_token(&session.access_token, &secret)?;
	let (verified_claims, verified_user) = verify_session(&db, &session.access_token, &secret)?;
	assert_eq!(verified_claims.sub, user_id);
	assert_eq!(verified_claims.sv, user.session_version);
	assert_eq!(verified_claims.sid, claims.sid);
	assert_eq!(verified_user.id, user_id);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE id = ?1 AND user_id = ?2",
			&[DbValue::Text(claims.sid.to_string()), DbValue::Text(user_id.to_string()),],
		)?,
		1
	);

	// Removing the allowlist row rejects the token even though it is still
	// signed, unexpired, and carries the current session version.
	db.execute(
		"DELETE FROM user_sessions WHERE id = ?1",
		vec![DbValue::Text(claims.sid.to_string())],
	)?;
	assert!(matches!(
		verify_session(&db, &session.access_token, &secret),
		Err(Error::InvalidToken)
	));

	// An expired session row is equally rejected.
	let fresh = issue_tokens(&db, &user, &secret)?;
	let fresh_claims = verify_access_token(&fresh.access_token, &secret)?;
	let past = (Utc::now() - ChronoDuration::hours(1)).to_rfc3339();
	db.execute(
		"UPDATE user_sessions SET expires_at = ?2 WHERE id = ?1",
		vec![DbValue::Text(fresh_claims.sid.to_string()), DbValue::Text(past)],
	)?;
	assert!(matches!(verify_session(&db, &fresh.access_token, &secret), Err(Error::InvalidToken)));

	// A bumped generation rejects the old token; a fresh session minted from
	// the updated row works again.
	let current = issue_tokens(&db, &user, &secret)?;
	assert!(verify_session(&db, &current.access_token, &secret).is_ok());
	bump_session_version(&db, user_id)?;
	let updated = load_user(&db, user_id)?;
	assert!(matches!(
		verify_session(&db, &current.access_token, &secret),
		Err(Error::InvalidToken)
	));
	let next = issue_tokens(&db, &updated, &secret)?;
	assert!(verify_session(&db, &next.access_token, &secret).is_ok());

	// Tokens without the `sid` or `sv` claim fail decoding.
	let now = Utc::now().timestamp() as usize;
	let key = EncodingKey::from_secret(secret.as_bytes())?;
	for legacy_claims in [
		serde_json::json!({
			"sub": updated.id.to_string(),
			"email": updated.email.to_string(),
			"name": null,
			"exp": now + 900,
			"iat": now,
			"sv": updated.session_version.value(),
		}),
		serde_json::json!({
			"sub": updated.id.to_string(),
			"email": updated.email.to_string(),
			"name": null,
			"exp": now + 900,
			"iat": now,
			"sid": SessionId::new().to_string(),
		}),
	] {
		let legacy = AccessToken::new(encode(&Header::default(), &legacy_claims, &key)?);
		assert!(matches!(verify_access_token(&legacy, &secret), Err(Error::Jwt(_))));
	}

	// A deleted account removes its session and invalidates the token.
	let deleted_id = seed_user(&db, UserId::new());
	let deleted_user = load_user(&db, deleted_id)?;
	let deleted_session = issue_tokens(&db, &deleted_user, &secret)?;
	db.execute("DELETE FROM users WHERE id = ?1", vec![DbValue::Text(deleted_id.to_string())])?;
	assert!(matches!(
		verify_session(&db, &deleted_session.access_token, &secret),
		Err(Error::InvalidToken)
	));
	Ok(())
}

#[tokio::test]
async fn logout_deletes_the_session_and_rejects_every_token_in_its_chain() -> Result<()> {
	let (db, secret, _dir) = open_store("frammy-auth-test-logout")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;

	let first = issue_tokens(&db, &user, &secret)?;
	let rotated = refresh(&db, &secret, &first.refresh_token).await?;
	let first_claims = verify_access_token(&first.access_token, &secret)?;
	let rotated_claims = verify_access_token(&rotated.access_token, &secret)?;
	assert_eq!(first_claims.sid, rotated_claims.sid);

	let other_session = issue_tokens(&db, &user, &secret)?;
	assert!(verify_session(&db, &first.access_token, &secret).is_ok());
	assert!(verify_session(&db, &rotated.access_token, &secret).is_ok());

	logout(&db, &secret, Some(&first.access_token), Some(&rotated.refresh_token)).await?;

	// Both access tokens in the session's refresh chain are dead immediately.
	assert!(matches!(verify_session(&db, &first.access_token, &secret), Err(Error::InvalidToken)));
	assert!(matches!(
		verify_session(&db, &rotated.access_token, &secret),
		Err(Error::InvalidToken)
	));
	assert!(matches!(
		refresh(&db, &secret, &rotated.refresh_token).await,
		Err(Error::InvalidToken)
	));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE id = ?1",
			&[DbValue::Text(first_claims.sid.to_string())],
		)?,
		0
	);
	// The other session is untouched: logout is per-session.
	assert!(verify_session(&db, &other_session.access_token, &secret).is_ok());

	// Logout with only the refresh cookie still finds and deletes its session.
	logout(&db, &secret, None, Some(&other_session.refresh_token)).await?;
	assert!(matches!(
		verify_session(&db, &other_session.access_token, &secret),
		Err(Error::InvalidToken)
	));
	Ok(())
}

#[tokio::test]
async fn refresh_rotates_within_the_same_session_and_enforces_the_session_version() -> Result<()> {
	let (db, secret, _dir) = open_store("frammy-auth-test-refresh")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;

	let session = issue_tokens(&db, &user, &secret)?;
	let original_claims = verify_access_token(&session.access_token, &secret)?;
	let rotated = refresh(&db, &secret, &session.refresh_token).await?;
	let rotated_claims = verify_access_token(&rotated.access_token, &secret)?;
	assert_eq!(original_claims.sid, rotated_claims.sid);
	assert_eq!(rotated_claims.sub, user_id);
	assert!(verify_session(&db, &rotated.access_token, &secret).is_ok());

	// The rotated token rotates onward under the same session.
	let next = refresh(&db, &secret, &rotated.refresh_token).await?;
	assert_eq!(verify_access_token(&next.access_token, &secret)?.sid, rotated_claims.sid);

	// One-time-use: replaying a consumed token fails and revokes the session,
	// so the rest of its chain is dead too.
	assert!(matches!(
		refresh(&db, &secret, &session.refresh_token).await,
		Err(Error::InvalidToken)
	));
	assert!(matches!(refresh(&db, &secret, &next.refresh_token).await, Err(Error::InvalidToken)));

	// A stale session generation is refused and marked consumed.
	let stale_session = issue_tokens(&db, &user, &secret)?;
	bump_session_version(&db, user_id)?;
	let stale_hash = token_hash(stale_session.refresh_token.expose());
	assert!(matches!(
		refresh(&db, &secret, &stale_session.refresh_token).await,
		Err(Error::InvalidToken)
	));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM refresh_tokens WHERE token_hash = ?1 AND consumed_at IS NOT NULL",
			&[DbValue::Text(stale_hash.expose().to_string())],
		)?,
		1
	);

	// A legacy row without a session id is consumed and refused too.
	let updated = load_user(&db, user_id)?;
	let legacy_token = Uuid::new_v4().to_string();
	let legacy_hash = token_hash(&legacy_token);
	let now = Utc::now();
	db.execute(
		"INSERT INTO refresh_tokens (id, user_id, token_hash, expires_at, created_at, session_version, session_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)",
		vec![
			DbValue::Text(RefreshTokenId::new().to_string()),
			DbValue::Text(user_id.to_string()),
			DbValue::Text(legacy_hash.expose().to_string()),
			DbValue::Text((now + ChronoDuration::days(1)).to_rfc3339()),
			DbValue::Text(now.to_rfc3339()),
			DbValue::Integer(updated.session_version.value() as i64),
		],
	)?;
	assert!(matches!(
		refresh(&db, &secret, &RefreshToken::new(legacy_token)).await,
		Err(Error::InvalidToken)
	));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM refresh_tokens WHERE token_hash = ?1",
			&[DbValue::Text(legacy_hash.expose().to_string())],
		)?,
		0
	);
	Ok(())
}

#[tokio::test]
async fn password_reset_updates_password_bumps_session_and_revokes_sessions() -> Result<()> {
	let (db, secret, _dir) = open_store("frammy-auth-test-reset")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;
	let old_hash = user.password_hash.clone();
	assert_eq!(user.session_version, SessionVersion::initial());

	let session = issue_tokens(&db, &user, &secret)?;
	let reset_token = issue_reset_token(&db, &user)?;
	let new_password = Password::try_new("new-password-123")?;

	reset_password(&db, &reset_token, &new_password).await?;

	let updated = load_user(&db, user_id)?;
	assert_ne!(updated.password_hash.expose(), old_hash.expose());
	assert_eq!(updated.session_version.value(), 1);
	assert!(matches!(
		verify_session(&db, &session.access_token, &secret),
		Err(Error::InvalidToken)
	));
	assert!(matches!(
		refresh(&db, &secret, &session.refresh_token).await,
		Err(Error::InvalidToken)
	));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE user_id = ?1",
			&[DbValue::Text(user_id.to_string())],
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM refresh_tokens WHERE user_id = ?1",
			&[DbValue::Text(user_id.to_string())],
		)?,
		0
	);
	// The reset token is consumed and no reset row remains.
	assert_eq!(
		db.count(
			"SELECT count(*) FROM password_reset_tokens WHERE user_id = ?1",
			&[DbValue::Text(user_id.to_string())],
		)?,
		0
	);
	assert!(matches!(
		reset_password(&db, &reset_token, &new_password).await,
		Err(Error::InvalidToken)
	));

	// The new password authenticates through the ordinary login path and
	// creates a fresh allowlisted session.
	let logged_in = login(
		&db,
		&secret,
		&ClientIp::from_ip(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
		LoginPayload {
			email: updated.email.clone(),
			password: new_password,
			setup_token: None,
			name: None,
		},
		None,
	)
	.await?;
	assert!(verify_session(&db, &logged_in.access_token, &secret).is_ok());
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE user_id = ?1",
			&[DbValue::Text(user_id.to_string())],
		)?,
		1
	);

	let wrong = login(
		&db,
		&secret,
		&ClientIp::from_ip(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
		LoginPayload {
			email: updated.email,
			password: Password::try_new("wrong-password-1")?,
			setup_token: None,
			name: None,
		},
		None,
	)
	.await;
	assert!(matches!(wrong, Err(Error::InvalidCredentials)));
	Ok(())
}

#[tokio::test]
async fn refresh_replay_of_a_rotated_token_revokes_its_session_only() -> Result<()> {
	let (db, secret, _dir) = open_store("frammy-auth-test-replay")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;

	let session = issue_tokens(&db, &user, &secret)?;
	let session_claims = verify_access_token(&session.access_token, &secret)?;
	let rotated = refresh(&db, &secret, &session.refresh_token).await?;
	let rotated_claims = verify_access_token(&rotated.access_token, &secret)?;
	assert_eq!(session_claims.sid, rotated_claims.sid);

	let other = issue_tokens(&db, &user, &secret)?;

	// Replaying the consumed token fails and revokes the session it came from.
	assert!(matches!(
		refresh(&db, &secret, &session.refresh_token).await,
		Err(Error::InvalidToken)
	));
	assert!(matches!(
		verify_session(&db, &session.access_token, &secret),
		Err(Error::InvalidToken)
	));
	assert!(matches!(
		verify_session(&db, &rotated.access_token, &secret),
		Err(Error::InvalidToken)
	));
	assert!(matches!(
		refresh(&db, &secret, &rotated.refresh_token).await,
		Err(Error::InvalidToken)
	));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE id = ?1",
			&[DbValue::Text(session_claims.sid.to_string())],
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM refresh_tokens WHERE session_id = ?1",
			&[DbValue::Text(session_claims.sid.to_string())],
		)?,
		0
	);

	// The other session is untouched.
	assert!(verify_session(&db, &other.access_token, &secret).is_ok());
	Ok(())
}

#[tokio::test]
async fn refresh_replay_of_an_expired_consumed_token_does_not_revoke() -> Result<()> {
	let (db, secret, _dir) = open_store("frammy-auth-test-replay-expired")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;

	let session = issue_tokens(&db, &user, &secret)?;
	let claims = verify_access_token(&session.access_token, &secret)?;
	let rotated = refresh(&db, &secret, &session.refresh_token).await?;

	// Backdate the consumed row's expiry; replaying it is inert.
	let old_hash = token_hash(session.refresh_token.expose());
	let past = (Utc::now() - ChronoDuration::hours(1)).to_rfc3339();
	db.execute(
		"UPDATE refresh_tokens SET expires_at = ?2 WHERE token_hash = ?1",
		vec![DbValue::Text(old_hash.expose().to_string()), DbValue::Text(past)],
	)?;
	assert!(matches!(
		refresh(&db, &secret, &session.refresh_token).await,
		Err(Error::InvalidToken)
	));

	// The session and rotated chain are still live.
	assert!(verify_session(&db, &rotated.access_token, &secret).is_ok());
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE id = ?1",
			&[DbValue::Text(claims.sid.to_string())],
		)?,
		1
	);
	let next = refresh(&db, &secret, &rotated.refresh_token).await?;
	assert!(verify_session(&db, &next.access_token, &secret).is_ok());
	Ok(())
}

#[tokio::test]
async fn session_refresh_stops_at_the_absolute_lifetime() -> Result<()> {
	let (db, secret, _dir) = open_store("frammy-auth-test-absolute")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;

	let session = issue_tokens(&db, &user, &secret)?;
	let claims = verify_access_token(&session.access_token, &secret)?;

	// Near the cap the sliding window clamps to absolute_expires_at.
	let cap = Utc::now() + ChronoDuration::hours(1);
	db.execute(
		"UPDATE user_sessions SET absolute_expires_at = ?2 WHERE id = ?1",
		vec![DbValue::Text(claims.sid.to_string()), DbValue::Text(cap.to_rfc3339())],
	)?;
	let rotated = refresh(&db, &secret, &session.refresh_token).await?;
	let rotated_claims = verify_access_token(&rotated.access_token, &secret)?;
	assert_eq!(rotated_claims.sid, claims.sid);
	let stored = db
		.get_record::<UserSession>(
			schemas::SESSIONS_FIND_BY_ID,
			vec![DbValue::Text(claims.sid.to_string())],
		)?
		.ok_or_else(|| Error::Auth("missing session".to_string()))?;
	assert_eq!(stored.expires_at, cap);
	assert_eq!(stored.absolute_expires_at, cap);

	// Once the absolute cap passes, refresh fails and the access token is
	// rejected even though expires_at is unchanged.
	let past = (Utc::now() - ChronoDuration::minutes(1)).to_rfc3339();
	db.execute(
		"UPDATE user_sessions SET absolute_expires_at = ?2 WHERE id = ?1",
		vec![DbValue::Text(claims.sid.to_string()), DbValue::Text(past)],
	)?;
	assert!(matches!(
		refresh(&db, &secret, &rotated.refresh_token).await,
		Err(Error::InvalidToken)
	));
	assert!(matches!(
		verify_session(&db, &rotated.access_token, &secret),
		Err(Error::InvalidToken)
	));
	Ok(())
}

#[tokio::test]
async fn forgot_password_replaces_the_previous_reset_token() -> Result<()> {
	let (db, _secret, _dir) = open_store("frammy-auth-test-forgot-replace")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;

	// Unknown email: silent and writes nothing.
	let unknown: Email = "nobody@example.com".parse()?;
	forgot_password(&db, &unknown).await?;
	assert_eq!(db.count("SELECT count(*) FROM password_reset_tokens", &[])?, 0);

	// A second forgot for the same account replaces the first token: one row
	// remains and the stale token no longer resets.
	let stale = issue_reset_token(&db, &user)?;
	forgot_password(&db, &user.email).await?;
	assert_eq!(
		db.count(
			"SELECT count(*) FROM password_reset_tokens WHERE user_id = ?1",
			&[DbValue::Text(user_id.to_string())],
		)?,
		1
	);
	let new_password = Password::try_new("new-password-123")?;
	assert!(matches!(reset_password(&db, &stale, &new_password).await, Err(Error::InvalidToken)));
	Ok(())
}

#[tokio::test]
async fn reset_token_is_bound_to_the_session_generation() -> Result<()> {
	let (db, _secret, _dir) = open_store("frammy-auth-test-reset-generation")?;
	let user_id = seed_user(&db, UserId::new());
	let user = load_user(&db, user_id)?;
	let old_hash = user.password_hash.clone();

	let token = issue_reset_token(&db, &user)?;
	bump_session_version(&db, user_id)?;
	let new_password = Password::try_new("new-password-123")?;
	assert!(matches!(reset_password(&db, &token, &new_password).await, Err(Error::InvalidToken)));
	let unchanged = load_user(&db, user_id)?;
	assert_eq!(unchanged.password_hash.expose(), old_hash.expose());
	Ok(())
}
