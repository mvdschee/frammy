use crate::{
	Error, Result,
	core::{
		handlers::filesystem,
		models::{
			artifact::artifacts::{
				Artifact, ArtifactId, ArtifactListItem, CreateArtifactPayload,
				UpdateArtifactPayload,
			},
			auth::UserId,
			config::DataDir,
			filesystem::ArtifactPath,
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
};
use chrono::Utc;

/// Creates an artifact and provisions its folder
/// `{data_dir}/{user_id}/artifacts/{id}`. The folder is created before the row
/// is inserted, so a provisioning failure never leaves a listed artifact
/// without its folder.
pub fn create_artifact(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	payload: CreateArtifactPayload,
) -> Result<Artifact> {
	let artifact = Artifact::try_new(user_id, payload.title, payload.kind)?;
	let folder = artifact_dir(data_dir, user_id, artifact.id)?;
	filesystem::create_dir(folder.as_ref())?;

	db.execute(
		schemas::ARTIFACTS_INSERT,
		vec![
			DbValue::Text(artifact.id.to_string()),
			DbValue::Text(artifact.user_id.to_string()),
			DbValue::Text(artifact.title.to_string()),
			DbValue::Text(artifact.kind.as_str().to_string()),
			DbValue::Text(artifact.created_at.to_rfc3339()),
			DbValue::Text(artifact.updated_at.to_rfc3339()),
		],
	)?;
	Ok(artifact)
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
	let artifact: Option<Artifact> =
		db.get_record(schemas::ARTIFACTS_FIND_BY_ID, vec![DbValue::Text(artifact_id.to_string())])?;

	match artifact {
		Some(a) if a.user_id == user_id => Ok(a),
		_ => Err(Error::NotFound("artifact not found".to_string())),
	}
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

	db.execute(
		schemas::ARTIFACTS_UPDATE_TITLE,
		vec![
			DbValue::Text(artifact.id.to_string()),
			DbValue::Text(artifact.title.to_string()),
			DbValue::Text(artifact.updated_at.to_rfc3339()),
		],
	)?;
	Ok(artifact)
}

/// Soft deletes an artifact and unlinks every conversation pointing at it.
/// Not owned, unknown or already deleted reads as not found.
pub fn delete_artifact(db: &Database, user_id: UserId, artifact_id: ArtifactId) -> Result<()> {
	load_owned_artifact(db, user_id, artifact_id)?;

	db.execute(
		schemas::CONVERSATIONS_UNLINK_ARTIFACT,
		vec![DbValue::Text(artifact_id.to_string())],
	)?;
	db.execute(
		schemas::ARTIFACTS_SOFT_DELETE,
		vec![DbValue::Text(artifact_id.to_string()), DbValue::Text(Utc::now().to_rfc3339())],
	)?;
	Ok(())
}

/// An artifact's folder: `{data_dir}/{user_id}/artifacts/{id}`, derived from
/// the id (never stored) and confined under the data dir via `safe_path`.
pub(crate) fn artifact_dir(
	data_dir: &DataDir,
	user_id: UserId,
	artifact_id: ArtifactId,
) -> Result<ArtifactPath> {
	filesystem::safe_path(data_dir.as_str(), &format!("{user_id}/artifacts/{artifact_id}"))
		.map(ArtifactPath::from)
}

#[cfg(test)]
#[path = "artifacts.test.rs"]
mod test;
