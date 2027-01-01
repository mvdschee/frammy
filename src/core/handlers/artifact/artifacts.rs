use crate::{
	Error, Result,
	core::{
		handlers::{
			filesystem,
			purge::{compensate_folder, enqueue_purge_job},
			storage::UserStorage,
		},
		models::{
			artifact::artifacts::{
				Artifact, ArtifactId, ArtifactListItem, ArtifactTitle, CreateArtifactPayload,
				LinkedArtifact, LinkedArtifactTarget, MAX_BULK_ARTIFACTS, MAX_LINKED_INJECTED,
				MintedPreviewToken, PreviewClaims, PreviewMediaType, PreviewToken, TrashedArtifact,
				UpdateArtifactPayload, VerifiedPreviewToken,
			},
			auth::{JwtId, JwtSecret, UnixSeconds, User, UserId},
			chat::conversations::{ConversationId, Title},
			config::{DataDir, StorageLimits},
			filesystem::ArtifactPath,
			lifecycle::{PurgeGeneration, PurgeTarget},
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
};
use chrono::Utc;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rusqlite::{OptionalExtension, params_from_iter};

/// Creates an artifact and provisions its folder
/// `{data_dir}/{user_id}/artifacts/{id}`. The folder is created before the row
/// is inserted, so a provisioning failure never leaves a listed artifact
/// without its folder.
pub fn create_artifact(
	db: &Database,
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	payload: CreateArtifactPayload,
) -> Result<Artifact> {
	let artifact = Artifact::try_new(user_id, payload.title, payload.kind)?;
	let folder = artifact_dir(data_dir, user_id, artifact.id)?;
	let storage = UserStorage::for_user(data_dir, user_id, limits)?;
	let folder_rel = storage.relative_to(folder.as_ref())?;
	storage.with_lock(|guard| guard.create_dir(&folder_rel))?;

	match db.execute(
		schemas::ARTIFACTS_INSERT,
		vec![
			DbValue::Text(artifact.id.to_string()),
			DbValue::Text(artifact.user_id.to_string()),
			DbValue::Text(artifact.title.to_string()),
			DbValue::Text(artifact.kind.as_str().to_string()),
			DbValue::Text(artifact.created_at.to_rfc3339()),
			DbValue::Text(artifact.updated_at.to_rfc3339()),
		],
	) {
		Ok(1) => Ok(artifact),
		Ok(_) => {
			compensate_folder(&storage, &folder_rel);
			Err(Error::Artifact("artifact could not be created".to_string()))
		},
		Err(e) => {
			compensate_folder(&storage, &folder_rel);
			Err(e)
		},
	}
}

/// The account's live artifacts, newest activity first, each carrying the
/// latest linked non-deleted conversation id for the sidebar.
pub fn list_artifacts(db: &Database, user_id: UserId) -> Result<Vec<ArtifactListItem>> {
	db.get_records(schemas::ARTIFACTS_LIST_BY_USER, vec![DbValue::Text(user_id.to_string())])
}

/// One artifact with the ownership check: another user's or a soft-deleted
/// artifact reads as not found (no existence leak).
pub fn get_artifact(db: &Database, user_id: UserId, artifact_id: ArtifactId) -> Result<Artifact> {
	load_owned_artifact(db, user_id, artifact_id)
}

/// One live artifact with the ownership check: another user's or a
/// soft-deleted artifact reads as not found. Shared with the conversation
/// handlers so an artifact link can only point at the caller's live artifact.
pub(crate) fn load_owned_artifact(
	db: &Database,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<Artifact> {
	let artifact: Option<Artifact> = db.get_record(
		schemas::ARTIFACTS_FIND_BY_ID,
		vec![DbValue::Text(artifact_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;

	artifact.ok_or_else(|| Error::NotFound("artifact not found".to_string()))
}

/// Copies the first linked chat's generated title onto the artifact, so a
/// design gets a name without a separate title request. Only the earliest
/// live linked chat may name it, and only while the artifact is untouched
/// since creation (no rename or earlier adoption).
pub fn adopt_chat_title(
	db: &Database,
	user_id: UserId,
	artifact_id: ArtifactId,
	conversation_id: ConversationId,
	title: &Title,
) -> Result<()> {
	let mut artifact = load_owned_artifact(db, user_id, artifact_id)?;
	if artifact.updated_at != artifact.created_at {
		return Ok(());
	}
	let older = db.count(
		schemas::CONVERSATIONS_LINKED_OLDER_COUNT,
		&[
			DbValue::Text(artifact_id.to_string()),
			DbValue::Text(conversation_id.to_string()),
			DbValue::Text(user_id.to_string()),
		],
	)?;
	if older > 0 {
		return Ok(());
	}
	artifact.title = ArtifactTitle::try_new(title)?;
	artifact.updated_at = Utc::now();
	let updated = db.execute(
		schemas::ARTIFACTS_UPDATE_TITLE,
		vec![
			DbValue::Text(artifact.id.to_string()),
			DbValue::Text(artifact.title.to_string()),
			DbValue::Text(artifact.updated_at.to_rfc3339()),
			DbValue::Text(user_id.to_string()),
		],
	)?;
	if updated != 1 {
		return Err(Error::NotFound("artifact not found".to_string()));
	}
	Ok(())
}

pub fn update_artifact(
	db: &Database,
	user_id: UserId,
	artifact_id: ArtifactId,
	payload: UpdateArtifactPayload,
) -> Result<Artifact> {
	let mut artifact = load_owned_artifact(db, user_id, artifact_id)?;
	artifact.title = payload.title;
	artifact.updated_at = Utc::now();

	let updated = db.execute(
		schemas::ARTIFACTS_UPDATE_TITLE,
		vec![
			DbValue::Text(artifact.id.to_string()),
			DbValue::Text(artifact.title.to_string()),
			DbValue::Text(artifact.updated_at.to_rfc3339()),
			DbValue::Text(user_id.to_string()),
		],
	)?;
	if updated != 1 {
		return Err(Error::NotFound("artifact not found".to_string()));
	}
	Ok(artifact)
}

/// Soft deletes an artifact, unlinks every conversation pointing at it, and
/// enqueues the folder's durable purge job in one transaction. Not owned,
/// unknown or already deleted reads as not found.
pub fn delete_artifact(db: &Database, user_id: UserId, artifact_id: ArtifactId) -> Result<()> {
	load_owned_artifact(db, user_id, artifact_id)?;
	let now = Utc::now();
	db.with_immediate_transaction(|tx| {
		tx.execute(
			schemas::CONVERSATIONS_UNLINK_ARTIFACT,
			params_from_iter(vec![
				DbValue::Text(artifact_id.to_string()),
				DbValue::Text(user_id.to_string()),
			]),
		)?;
		let updated = tx.execute(
			schemas::ARTIFACTS_SOFT_DELETE,
			params_from_iter(vec![
				DbValue::Text(artifact_id.to_string()),
				DbValue::Text(now.to_rfc3339()),
				DbValue::Text(user_id.to_string()),
			]),
		)?;
		if updated != 1 {
			return Err(Error::NotFound("artifact not found".to_string()));
		}
		enqueue_purge_job(
			tx,
			PurgeTarget::Artifact(artifact_id),
			user_id,
			PurgeGeneration::new(),
			now,
		)
	})
}

/// The account's soft-deleted artifacts, newest deletion first (the
/// settings' "recently deleted" section).
pub fn list_trashed_artifacts(db: &Database, user_id: UserId) -> Result<Vec<TrashedArtifact>> {
	db.get_records(
		schemas::ARTIFACTS_LIST_TRASHED_BY_USER,
		vec![DbValue::Text(user_id.to_string())],
	)
}

/// Undoes a batch soft delete and cancels each restored artifact's pending
/// purge job in the same transaction; ids the caller does not own, or whose
/// purge already claimed into `purging`, are not matched. The returned count
/// is the rows the caller's own ids restored; the web handler reads a
/// shortfall as not found.
pub fn restore_artifacts_bulk(
	db: &Database,
	user_id: UserId,
	artifact_ids: &[ArtifactId],
) -> Result<usize> {
	if artifact_ids.is_empty() {
		return Ok(0);
	}
	if artifact_ids.len() > MAX_BULK_ARTIFACTS {
		return Err(Error::Artifact(format!("at most {MAX_BULK_ARTIFACTS} artifacts per request")));
	}
	let now = Utc::now().to_rfc3339();
	db.with_immediate_transaction(|tx| {
		let mut restored = 0usize;
		for id in artifact_ids {
			restored += tx.execute(
				schemas::ARTIFACTS_RESTORE_ONE,
				params_from_iter(vec![
					DbValue::Text(id.to_string()),
					DbValue::Text(user_id.to_string()),
				]),
			)?;
			tx.execute(
				schemas::PURGE_JOB_CANCEL_ARTIFACT_RESTORED,
				params_from_iter(vec![
					DbValue::Text(id.to_string()),
					DbValue::Text(user_id.to_string()),
					DbValue::Text(now.clone()),
				]),
			)?;
		}
		Ok(restored)
	})
}

/// Links two of the caller's live artifacts: `from_id` gains `to_id` as its
/// linked artifact. No kind rules — any artifact may link to any other; only
/// a self-link is refused. An artifact carries at most one link (a design
/// links one design system, while any number of designs may point at the
/// same system; the unique index in migration 0020 is the backstop), so
/// re-adding the same target is a no-op and a second target reads as a
/// conflict. A stale link whose target sits in the trash never injects and
/// hides from the list; it stops blocking a new link by being replaced here.
pub fn add_artifact_link(
	db: &Database,
	user_id: UserId,
	from_id: ArtifactId,
	to_id: ArtifactId,
) -> Result<()> {
	if from_id == to_id {
		return Err(Error::Artifact("an artifact cannot link to itself".to_string()));
	}
	load_owned_artifact(db, user_id, from_id)?;
	load_owned_artifact(db, user_id, to_id)?;

	db.with_immediate_transaction(|tx| {
		tx.execute(
			schemas::ARTIFACT_LINKS_DELETE_DEAD_TARGETED,
			params_from_iter(vec![DbValue::Text(from_id.to_string())]),
		)?;
		let existing: Option<String> = tx
			.query_row(
				schemas::ARTIFACT_LINKS_TARGET_FOR_SOURCE,
				params_from_iter(vec![DbValue::Text(from_id.to_string())]),
				|row| row.get(0),
			)
			.optional()?;
		match existing {
			Some(id) if id == to_id.to_string() => Ok(()),
			Some(_) => {
				Err(Error::Conflict("an artifact can link to only one other artifact".to_string()))
			},
			None => {
				tx.execute(
					schemas::ARTIFACT_LINKS_ADD,
					params_from_iter(vec![
						DbValue::Text(from_id.to_string()),
						DbValue::Text(to_id.to_string()),
						DbValue::Text(Utc::now().to_rfc3339()),
						DbValue::Text(user_id.to_string()),
					]),
				)?;
				Ok(())
			},
		}
	})
}

/// Removes one link from the caller's live artifact. Not found when the
/// source is foreign, deleted, or the link does not exist.
pub fn remove_artifact_link(
	db: &Database,
	user_id: UserId,
	from_id: ArtifactId,
	to_id: ArtifactId,
) -> Result<()> {
	load_owned_artifact(db, user_id, from_id)?;

	let removed = db.execute(
		schemas::ARTIFACT_LINKS_REMOVE,
		vec![
			DbValue::Text(from_id.to_string()),
			DbValue::Text(to_id.to_string()),
			DbValue::Text(user_id.to_string()),
		],
	)?;
	if removed != 1 {
		return Err(Error::NotFound("artifact link not found".to_string()));
	}
	Ok(())
}

/// The live linked targets of one owned artifact, in link order. A
/// soft-deleted target simply doesn't appear; hard-deleted ones cascade away.
pub fn list_artifact_links(
	db: &Database,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<Vec<LinkedArtifactTarget>> {
	load_owned_artifact(db, user_id, artifact_id)?;

	db.get_records(
		schemas::ARTIFACT_LINKS_LIST_FOR_SOURCE,
		vec![DbValue::Text(artifact_id.to_string()), DbValue::Text(user_id.to_string())],
	)
}

/// Resolves one artifact's outgoing links into model-facing `LinkedArtifact`s:
/// owned, non-deleted targets only (the list query filters those already;
/// the database caps the source at one link), each with its confined folder
/// path. Shared by the system-prompt build and the tool context so both see
/// the same resolution.
pub fn resolve_linked_artifacts(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<Vec<LinkedArtifact>> {
	let targets = list_artifact_links(db, user_id, artifact_id)?;
	let mut linked = Vec::with_capacity(targets.len().min(MAX_LINKED_INJECTED));
	for target in targets.into_iter().take(MAX_LINKED_INJECTED) {
		let folder = artifact_dir(data_dir, user_id, target.id)?;
		linked.push(LinkedArtifact {
			id: target.id,
			title: target.title,
			kind: target.kind,
			folder: folder.into(),
		});
	}
	Ok(linked)
}

/// An artifact's folder: `{data_dir}/{user_id}/artifacts/{id}`, derived from
/// the id (never stored) and confined under the data dir via `safe_path`.
pub(crate) fn artifact_dir(
	data_dir: &DataDir,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<ArtifactPath> {
	filesystem::safe_path(data_dir.as_str(), &format!("{user_id}/artifacts/{artifact_id}"))
		.and_then(ArtifactPath::try_new)
}

/// Largest preview file read into memory (the share-file cap).
const PREVIEW_MAX_BYTES: u64 = 25 * 1024 * 1024;

/// Lifetime of a preview token: only needs to cover loading the page and its
/// assets; every reload/focus mints a fresh one.
pub const PREVIEW_TOKEN_TTL_SECS: usize = 2 * 60;

/// Audience claim that separates preview tokens from session access tokens.
pub const PREVIEW_TOKEN_AUDIENCE: &str = "artifact-preview";

/// Mints a preview token for one live artifact the caller owns. Not owned,
/// unknown or deleted reads as not found (no token for anything else).
pub fn mint_preview_token(
	db: &Database,
	user_id: UserId,
	artifact_id: ArtifactId,
	jwt_secret: &JwtSecret,
) -> Result<MintedPreviewToken> {
	load_owned_artifact(db, user_id, artifact_id)?;
	let user = db
		.get_record::<User>(schemas::USERS_FIND_BY_ID, vec![DbValue::Text(user_id.to_string())])?
		.ok_or(Error::InvalidToken)?;

	let now = Utc::now().timestamp() as usize;
	let jti = JwtId::new();
	let claims = PreviewClaims {
		sub: user_id,
		art: artifact_id,
		aud: PREVIEW_TOKEN_AUDIENCE.to_string(),
		exp: UnixSeconds::new(now + PREVIEW_TOKEN_TTL_SECS),
		iat: UnixSeconds::new(now),
		jti,
		sv: user.session_version,
	};
	let key =
		EncodingKey::from_secret(jwt_secret.as_bytes()).map_err(|e| Error::Auth(e.to_string()))?;

	let token = encode(&Header::default(), &claims, &key)
		.map_err(|e| Error::Auth(e.to_string()))
		.map(PreviewToken::new)?;
	Ok(MintedPreviewToken {
		token,
		jti,
	})
}

/// Verifies a preview token and returns the user and token id it carries. The
/// artifact id must match the claim, and the audience/expiry checks reject
/// session tokens, tampered tokens and expired previews.
pub fn verify_preview_token(
	token: &PreviewToken,
	jwt_secret: &JwtSecret,
	artifact_id: ArtifactId,
) -> Result<VerifiedPreviewToken> {
	let key = DecodingKey::from_secret(jwt_secret.as_bytes())?;
	let mut validation = Validation::new(Algorithm::HS256);
	validation.set_audience(&[PREVIEW_TOKEN_AUDIENCE]);
	validation.set_required_spec_claims(&["exp", "aud"]);

	let claims = decode::<PreviewClaims>(token.expose(), &key, &validation)?.claims;
	if claims.art != artifact_id {
		return Err(Error::InvalidToken);
	}
	Ok(VerifiedPreviewToken {
		user_id: claims.sub,
		jti: claims.jti,
		session_version: claims.sv,
	})
}

/// Verifies a preview token against the live session: signature and claims,
/// then the owner's existence and current session version. A password reset
/// invalidates every live preview token.
pub fn verify_preview_session(
	db: &Database,
	token: &PreviewToken,
	jwt_secret: &JwtSecret,
	artifact_id: ArtifactId,
) -> Result<VerifiedPreviewToken> {
	let verified = verify_preview_token(token, jwt_secret, artifact_id)?;
	let user = db
		.get_record::<User>(
			schemas::USERS_FIND_BY_ID,
			vec![DbValue::Text(verified.user_id.to_string())],
		)?
		.ok_or(Error::InvalidToken)?;
	if user.session_version != verified.session_version {
		return Err(Error::InvalidToken);
	}
	Ok(verified)
}

/// One artifact file ready to serve to its owner in the preview iframe.
pub struct PreviewFile {
	pub bytes: Vec<u8>,
	pub media_type: PreviewMediaType,
}

/// Loads one artifact file for preview serving. Ownership first (another
/// user's or a soft-deleted artifact reads as not found), an empty path is
/// the folder's `index.html`, the raw URL path is validated into a relative
/// path and confined under the artifact folder by `safe_path`, then read
/// through `read_regular_file` (symlinks and non-regular files rejected, so a
/// directory never lists). Every file failure reads as not found, so the
/// route cannot leak what exists.
pub fn load_preview_file(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	artifact_id: ArtifactId,
	raw_path: &str,
) -> Result<PreviewFile> {
	let not_found = || Error::NotFound("file not found".to_string());

	let artifact = load_owned_artifact(db, user_id, artifact_id)?;
	let folder = artifact_dir(data_dir, artifact.user_id, artifact.id)?;

	let raw_path = if raw_path.is_empty() {
		"index.html"
	} else {
		raw_path
	};
	let relative = filesystem::validate_relative(raw_path).map_err(|_| not_found())?;
	let bytes = filesystem::read_regular_under(folder.as_ref(), &relative, PREVIEW_MAX_BYTES)
		.map_err(|_| not_found())?;

	Ok(PreviewFile {
		bytes,
		media_type: PreviewMediaType::for_path(relative.as_str()),
	})
}

/// Trims, rejects empty, and cuts to `max_chars` on a character boundary.
/// Shared by the tolerant document parsers (`studio`, `canvas`).
pub(super) fn bounded_trimmed(raw: &str, max_chars: usize) -> Option<String> {
	let trimmed = raw.trim();
	if trimmed.is_empty() {
		return None;
	}
	match trimmed.char_indices().nth(max_chars) {
		Some((cut, _)) => Some(trimmed[..cut].trim_end().to_string()),
		None => Some(trimmed.to_string()),
	}
}

#[cfg(test)]
#[path = "artifacts.test.rs"]
mod test;
