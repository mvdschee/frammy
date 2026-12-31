//! Project store: CRUD, the shared working folder, its file listing and
//! serving.

use crate::{
	Error, Result,
	core::{
		handlers::{
			filesystem,
			purge::{compensate_folder, enqueue_purge_job},
			storage::UserStorage,
		},
		models::{
			auth::UserId,
			chat::conversations::StoredBytes,
			config::{DataDir, StorageLimits},
			filesystem::ProjectPath,
			lifecycle::{PurgeGeneration, PurgeTarget},
			project::projects::{
				CreateProjectPayload, Project, ProjectFileEntry, ProjectFileName, ProjectId,
				UpdateProjectPayload,
			},
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
};
use chrono::Utc;
use rusqlite::params_from_iter;

/// Most files the project page lists from the shared folder.
pub const PROJECT_FILES_LIST_MAX: usize = 200;
/// Most files the system prompt's project files index includes.
pub const PROJECT_FILES_PROMPT_MAX: usize = 100;

/// Creates a project and provisions its shared folder
/// `{data_dir}/{user_id}/projects/{id}`. The folder is created before the row
/// is inserted, so a provisioning failure never leaves a listed project
/// without its folder.
pub fn create_project(
	db: &Database,
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	payload: CreateProjectPayload,
) -> Result<Project> {
	let project =
		Project::try_new(user_id, payload.title, payload.description, payload.instruction)?;
	let folder = project_dir(data_dir, user_id, project.id)?;
	let storage = UserStorage::for_user(data_dir, user_id, limits)?;
	let folder_rel = storage.relative_to(folder.as_ref())?;
	storage.with_lock(|guard| guard.create_dir(&folder_rel))?;

	match db.execute(
		schemas::PROJECTS_INSERT,
		vec![
			DbValue::Text(project.id.to_string()),
			DbValue::Text(project.user_id.to_string()),
			DbValue::Text(project.title.to_string()),
			DbValue::Text(project.description.clone().map(|d| d.to_string()).unwrap_or_default()),
			DbValue::Text(project.instruction.clone().map(|i| i.to_string()).unwrap_or_default()),
			DbValue::Text(project.created_at.to_rfc3339()),
			DbValue::Text(project.updated_at.to_rfc3339()),
		],
	) {
		Ok(1) => Ok(project),
		Ok(_) => {
			compensate_folder(&storage, &folder_rel);
			Err(Error::Project("project could not be created".to_string()))
		},
		Err(e) => {
			compensate_folder(&storage, &folder_rel);
			Err(e)
		},
	}
}

/// The account's projects, newest activity first.
pub fn list_projects(db: &Database, user_id: UserId) -> Result<Vec<Project>> {
	db.get_records(schemas::PROJECTS_LIST_BY_USER, vec![DbValue::Text(user_id.to_string())])
}

/// One project with the ownership check: another user's or unknown project
/// reads as not found (no existence leak).
pub fn get_project(db: &Database, user_id: UserId, project_id: ProjectId) -> Result<Project> {
	load_owned_project(db, user_id, project_id)
}

/// One owned project. Shared with the conversation handlers so a chat can
/// only belong to the caller's own project.
pub(crate) fn load_owned_project(
	db: &Database,
	user_id: UserId,
	project_id: ProjectId,
) -> Result<Project> {
	let project: Option<Project> = db.get_record(
		schemas::PROJECTS_FIND_BY_ID,
		vec![DbValue::Text(project_id.to_string()), DbValue::Text(user_id.to_string())],
	)?;

	project.ok_or_else(|| Error::NotFound("project not found".to_string()))
}

/// Updates one owned project's title, description and instruction. Absent
/// payload fields stay unchanged; the handler's double options already
/// resolved clears to `None`.
pub fn update_project(
	db: &Database,
	user_id: UserId,
	project_id: ProjectId,
	payload: UpdateProjectPayload,
) -> Result<Project> {
	let mut project = load_owned_project(db, user_id, project_id)?;
	if let Some(title) = payload.title {
		project.title = title;
	}
	if let Some(description) = payload.description {
		project.description = description;
	}
	if let Some(instruction) = payload.instruction {
		project.instruction = instruction;
	}
	project.updated_at = Utc::now();

	let updated = db.execute(
		schemas::PROJECTS_UPDATE,
		vec![
			DbValue::Text(project.id.to_string()),
			DbValue::Text(project.title.to_string()),
			DbValue::Text(project.description.clone().map(|d| d.to_string()).unwrap_or_default()),
			DbValue::Text(project.instruction.clone().map(|i| i.to_string()).unwrap_or_default()),
			DbValue::Text(project.updated_at.to_rfc3339()),
			DbValue::Text(user_id.to_string()),
		],
	)?;
	if updated != 1 {
		return Err(Error::NotFound("project not found".to_string()));
	}
	Ok(project)
}

/// Deletes one owned project, unlinks its chats (they stay, unfiled) and
/// enqueues the shared folder's durable purge job in one transaction. The
/// folder is removed after the trash retention window.
pub fn delete_project(db: &Database, user_id: UserId, project_id: ProjectId) -> Result<()> {
	load_owned_project(db, user_id, project_id)?;
	let now = Utc::now();
	db.with_immediate_transaction(|tx| {
		tx.execute(
			schemas::CONVERSATIONS_UNLINK_PROJECT,
			params_from_iter(vec![
				DbValue::Text(project_id.to_string()),
				DbValue::Text(user_id.to_string()),
			]),
		)?;
		let deleted = tx.execute(
			schemas::PROJECTS_DELETE,
			params_from_iter(vec![
				DbValue::Text(project_id.to_string()),
				DbValue::Text(user_id.to_string()),
			]),
		)?;
		if deleted != 1 {
			return Err(Error::NotFound("project not found".to_string()));
		}
		enqueue_purge_job(
			tx,
			PurgeTarget::Project(project_id),
			user_id,
			PurgeGeneration::new(),
			now,
		)
	})
}

/// A project's shared folder: `{data_dir}/{user_id}/projects/{id}`, derived
/// from the id (never stored) and confined under the data dir via `safe_path`.
pub(crate) fn project_dir(
	data_dir: &DataDir,
	user_id: UserId,
	project_id: ProjectId,
) -> Result<ProjectPath> {
	filesystem::safe_path(data_dir.as_str(), &format!("{user_id}/projects/{project_id}"))
		.and_then(ProjectPath::try_new)
}

/// Up to [`PROJECT_FILES_PROMPT_MAX`] relative paths in the project's shared
/// folder, for the system prompt index. The caller has already loaded the
/// owned project.
pub fn file_index(
	data_dir: &DataDir,
	user_id: UserId,
	project_id: ProjectId,
) -> Result<Vec<String>> {
	let folder = project_dir(data_dir, user_id, project_id)?;
	let entries = filesystem::list_regular_files(folder.as_ref(), PROJECT_FILES_PROMPT_MAX)?;

	Ok(entries.into_iter().map(|(path, _)| path.as_str().to_string()).collect())
}

/// Lists the files in an owned project's shared folder for the project page.
pub fn list_project_files(
	db: &Database,
	data_dir: &DataDir,
	user_id: UserId,
	project_id: ProjectId,
) -> Result<Vec<ProjectFileEntry>> {
	load_owned_project(db, user_id, project_id)?;
	let folder = project_dir(data_dir, user_id, project_id)?;
	let entries = filesystem::list_regular_files(folder.as_ref(), PROJECT_FILES_LIST_MAX)?;

	Ok(entries
		.into_iter()
		.map(|(path, size)| ProjectFileEntry {
			path,
			size: StoredBytes::new(size),
		})
		.collect())
}

/// Writes one uploaded file into an owned project's shared folder, at the
/// root under its validated file name (an existing file of the same name is
/// replaced).
pub fn upload_project_file(
	db: &Database,
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	project_id: ProjectId,
	file_name: ProjectFileName,
	content: &[u8],
) -> Result<ProjectFileEntry> {
	filesystem::check_upload_size(content, limits.max_upload_bytes)?;
	let project = load_owned_project(db, user_id, project_id)?;
	let folder = project_dir(data_dir, project.user_id, project.id)?;
	let relative = filesystem::validate_relative(file_name.as_str())?;
	let storage = UserStorage::for_user(data_dir, project.user_id, limits)?;
	let folder_rel = storage.relative_to(folder.as_ref())?;
	let target = folder_rel.join(&relative)?;
	storage.with_lock(|guard| guard.write_file(&target, content))?;

	Ok(ProjectFileEntry {
		path: relative,
		size: StoredBytes::new(content.len() as u64),
	})
}

/// Serves one file from an owned project's shared folder. Ownership first
/// (another user's or unknown project reads as not found), then the path is
/// validated and confined under the folder; every file failure reads as not
/// found so the route cannot leak what exists.
pub fn load_project_file(
	db: &Database,
	data_dir: &DataDir,
	limits: &StorageLimits,
	user_id: UserId,
	project_id: ProjectId,
	raw_path: &str,
) -> Result<filesystem::ServedFile> {
	let not_found = || Error::NotFound("file not found".to_string());
	load_owned_project(db, user_id, project_id)?;
	let folder = project_dir(data_dir, user_id, project_id)?;
	filesystem::serve_file_under(folder.as_ref(), raw_path, limits.max_upload_bytes as u64)
		.map_err(|_| not_found())
}

#[cfg(test)]
#[path = "projects.test.rs"]
mod tests;
