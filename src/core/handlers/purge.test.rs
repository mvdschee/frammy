use super::*;
use crate::{
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::{
		handlers::{
			artifact::artifacts::{artifact_dir, create_artifact, delete_artifact},
			chat::conversations::{delete_conversation, restore_conversations_bulk, workspace_dir},
			project::projects::{create_project, delete_project, project_dir},
		},
		models::{
			artifact::artifacts::{ArtifactKind, ArtifactTitle, CreateArtifactPayload},
			auth::UserId,
			chat::conversations::{ChatMessageId, ConversationId},
			filesystem::SafePath,
			project::projects::{CreateProjectPayload, ProjectTitle},
		},
	},
	repository::db::DbValue,
	utils::{TestDir, seed_user, write_test_file},
};
use chrono::Duration;
use std::sync::Arc;

fn open_store(name: &str) -> Result<(Arc<Database>, DataDir, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	let data_dir = DataDir::try_new(&dir_str)?;
	Ok((Arc::new(db), data_dir, dir))
}

fn context(db: &Arc<Database>, data_dir: &DataDir) -> PurgeContext {
	PurgeContext {
		db: Arc::clone(db),
		data_dir: Arc::new(data_dir.clone()),
		limits: Arc::new(crate::core::models::config::StorageLimits::defaults()),
		streams: Arc::new(StreamRegistry::default()),
	}
}

fn seed_conversation(db: &Database, user: UserId) -> Result<ConversationId> {
	let id = ConversationId::new();
	let now = "2026-05-30T00:00:00+00:00".to_string();
	db.execute(
		schemas::CONVERSATIONS_INSERT,
		vec![
			DbValue::Text(id.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text(String::new()),
			DbValue::Text("openrouter".to_string()),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Integer(0),
			DbValue::Text(now.clone()),
			DbValue::Text(now),
		],
	)?;
	Ok(id)
}

fn job(db: &Database, kind: &str, id: &str) -> Result<Option<PurgeJob>> {
	db.get_record(
		schemas::PURGE_JOB_FIND,
		vec![DbValue::Text(kind.to_string()), DbValue::Text(id.to_string())],
	)
}

fn seed_children(db: &Database, user: UserId, conversation: ConversationId) -> Result<()> {
	let message_id = ChatMessageId::new();
	let now = "2026-05-30T00:00:00+00:00".to_string();
	db.execute(
		schemas::MESSAGES_INSERT,
		vec![
			DbValue::Text(message_id.to_string()),
			DbValue::Text(conversation.to_string()),
			DbValue::Text("user".to_string()),
			DbValue::Text("hello".to_string()),
			DbValue::Text(String::new()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(now.clone()),
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Null,
			DbValue::Text(user.to_string()),
		],
	)?;
	db.execute(
		schemas::ATTACHMENTS_INSERT,
		vec![
			DbValue::Text(message_id.to_string()),
			DbValue::Text(
				crate::core::models::chat::conversations::AttachmentId::new().to_string(),
			),
			DbValue::Text(user.to_string()),
			DbValue::Text(conversation.to_string()),
			DbValue::Integer(1),
			DbValue::Text(now.clone()),
			DbValue::Text("text/plain".to_string()),
			DbValue::Text("note.txt".to_string()),
		],
	)?;
	db.execute(
		schemas::COMPACTIONS_INSERT,
		vec![
			DbValue::Text(uuid::Uuid::new_v4().to_string()),
			DbValue::Text(conversation.to_string()),
			DbValue::Text("summary".to_string()),
			DbValue::Text("[]".to_string()),
			DbValue::Integer(1),
			DbValue::Integer(1),
			DbValue::Text("openai/gpt-4o-mini".to_string()),
			DbValue::Null,
			DbValue::Text(now.clone()),
			DbValue::Text(user.to_string()),
		],
	)?;
	db.execute(
		schemas::MEMORY_PROGRESS_UPSERT,
		vec![
			DbValue::Text(conversation.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text(message_id.to_string()),
			DbValue::Text(now.clone()),
			DbValue::Text(now),
		],
	)?;
	Ok(())
}

fn seed_workspace(data_dir: &DataDir, user: UserId, conversation: ConversationId) -> Result<()> {
	let workspace = workspace_dir(data_dir, user, conversation)?;
	write_test_file(workspace.as_str(), "notes.txt", b"workspace")?;
	Ok(())
}

fn child_counts(db: &Database, conversation: ConversationId) -> Result<(i64, i64, i64, i64)> {
	let id = DbValue::Text(conversation.to_string());
	let count = |sql: &str| db.count(sql, &[DbValue::Text(conversation.to_string())]);
	let messages = count("SELECT count(*) FROM messages WHERE conversation_id = ?1")?;
	let attachments = count("SELECT count(*) FROM message_attachments WHERE conversation_id = ?1")?;
	let compactions =
		count("SELECT count(*) FROM conversation_compactions WHERE conversation_id = ?1")?;
	let progress = count("SELECT count(*) FROM memory_progress WHERE conversation_id = ?1")?;
	let _ = id;
	Ok((messages, attachments, compactions, progress))
}

#[tokio::test]
async fn purge_job_lifecycle_removes_conversation_and_children() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-lifecycle")?;
	let user = seed_user(&db, UserId::new());
	let conversation = seed_conversation(&db, user)?;
	seed_children(&db, user, conversation)?;
	seed_workspace(&data_dir, user, conversation)?;

	delete_conversation(&db, user, conversation)?;
	let pending = job(&db, "conversation", &conversation.to_string())?
		.ok_or_else(|| Error::Database("missing purge job".to_string()))?;
	assert_eq!(pending.state, PurgeState::Pending);
	assert_eq!(child_counts(&db, conversation)?, (1, 1, 1, 1));
	let workspace = workspace_dir(&data_dir, user, conversation)?;
	assert!(std::path::Path::new(workspace.as_str()).exists());

	// Inside the retention window the job is not due.
	tick_at(context(&db, &data_dir), Utc::now()).await?;
	assert!(job(&db, "conversation", &conversation.to_string())?.is_some());
	assert_eq!(child_counts(&db, conversation)?, (1, 1, 1, 1));
	assert!(std::path::Path::new(workspace.as_str()).exists());

	// Past the retention window the workspace, children, row and job go.
	let later = Utc::now() + Duration::hours(25);
	tick_at(context(&db, &data_dir), later).await?;
	assert!(job(&db, "conversation", &conversation.to_string())?.is_none());
	assert_eq!(child_counts(&db, conversation)?, (0, 0, 0, 0));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM conversations WHERE id = ?1",
			&[DbValue::Text(conversation.to_string())],
		)?,
		0
	);
	assert!(!std::path::Path::new(workspace.as_str()).exists());
	Ok(())
}

#[tokio::test]
async fn restore_before_claim_cancels_the_job_and_claim_blocks_restore() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-restore-ordering")?;
	let user = seed_user(&db, UserId::new());

	// Restore before purging starts: the pending job is cancelled and a later
	// purge leaves the live conversation and its workspace alone.
	let restored = seed_conversation(&db, user)?;
	seed_workspace(&data_dir, user, restored)?;
	delete_conversation(&db, user, restored)?;
	assert_eq!(restore_conversations_bulk(&db, user, &[restored])?, 1);
	let cancelled = job(&db, "conversation", &restored.to_string())?
		.ok_or_else(|| Error::Database("missing purge job".to_string()))?;
	assert_eq!(cancelled.state, PurgeState::Cancelled);
	let workspace = workspace_dir(&data_dir, user, restored)?;
	tick_at(context(&db, &data_dir), Utc::now() + Duration::hours(25)).await?;
	assert!(
		db.count(
			"SELECT count(*) FROM conversations WHERE id = ?1 AND deleted_at IS NULL",
			&[DbValue::Text(restored.to_string())],
		)? == 1
	);
	assert!(std::path::Path::new(workspace.as_str()).exists());
	assert!(job(&db, "conversation", &restored.to_string())?.is_none());

	// Claimed into purging (simulated crash right after the claim): a restore
	// cannot resurrect the target, and the next tick finishes the purge.
	let claimed = seed_conversation(&db, user)?;
	seed_workspace(&data_dir, user, claimed)?;
	delete_conversation(&db, user, claimed)?;
	let now = Utc::now();
	let cutoff = now + Duration::hours(25) - TRASH_RETENTION;
	let pending = job(&db, "conversation", &claimed.to_string())?
		.ok_or_else(|| Error::Database("missing purge job".to_string()))?;
	assert!(claim_conversation_job(&db, &pending, now, cutoff)?);
	assert_eq!(
		job(&db, "conversation", &claimed.to_string())?.map(|job| job.state),
		Some(PurgeState::Purging)
	);
	assert_eq!(restore_conversations_bulk(&db, user, &[claimed])?, 0);
	assert!(
		db.count(
			"SELECT count(*) FROM conversations WHERE id = ?1 AND deleted_at IS NOT NULL",
			&[DbValue::Text(claimed.to_string())],
		)? == 1
	);
	let workspace = workspace_dir(&data_dir, user, claimed)?;
	tick_at(context(&db, &data_dir), now + Duration::hours(25)).await?;
	assert!(job(&db, "conversation", &claimed.to_string())?.is_none());
	assert_eq!(
		db.count(
			"SELECT count(*) FROM conversations WHERE id = ?1",
			&[DbValue::Text(claimed.to_string())],
		)?,
		0
	);
	assert!(!std::path::Path::new(workspace.as_str()).exists());
	Ok(())
}

#[test]
fn a_stale_generation_cannot_claim_or_finalize_a_new_deletion() -> Result<()> {
	let (db, _data_dir, _dir) = open_store("frammy-purge-test-generation")?;
	let user = seed_user(&db, UserId::new());
	let conversation = seed_conversation(&db, user)?;

	delete_conversation(&db, user, conversation)?;
	let first = job(&db, "conversation", &conversation.to_string())?
		.ok_or_else(|| Error::Database("missing purge job".to_string()))?;
	restore_conversations_bulk(&db, user, &[conversation])?;
	delete_conversation(&db, user, conversation)?;
	let second = job(&db, "conversation", &conversation.to_string())?
		.ok_or_else(|| Error::Database("missing purge job".to_string()))?;
	assert_ne!(first.generation, second.generation);

	let now = Utc::now();
	let cutoff = now + Duration::hours(25) - TRASH_RETENTION;
	assert!(!claim_conversation_job(&db, &first, now, cutoff)?);
	assert!(finalize_conversation(&db, &first, conversation).is_err());
	assert_eq!(
		job(&db, "conversation", &conversation.to_string())?.map(|job| job.generation),
		Some(second.generation)
	);
	Ok(())
}

#[tokio::test]
async fn failed_workspace_removal_leaves_a_retryable_job_and_rows_intact() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-failed-removal")?;
	let user = seed_user(&db, UserId::new());
	let conversation = seed_conversation(&db, user)?;
	seed_children(&db, user, conversation)?;
	seed_workspace(&data_dir, user, conversation)?;
	delete_conversation(&db, user, conversation)?;

	// Force the workspace removal to fail: a regular file where the folder
	// should be is rejected by the confined removal.
	let workspace = workspace_dir(&data_dir, user, conversation)?;
	std::fs::remove_dir_all(workspace.as_str())?;
	std::fs::write(workspace.as_str(), b"blocker")?;

	let later = Utc::now() + Duration::hours(25);
	tick_at(context(&db, &data_dir), later).await?;
	let failed = job(&db, "conversation", &conversation.to_string())?
		.ok_or_else(|| Error::Database("missing purge job".to_string()))?;
	assert_eq!(failed.state, PurgeState::Purging);
	assert!(failed.last_error.is_some());
	assert!(failed.attempts >= 1);
	assert_eq!(child_counts(&db, conversation)?, (1, 1, 1, 1));
	assert!(
		db.count(
			"SELECT count(*) FROM conversations WHERE id = ?1",
			&[DbValue::Text(conversation.to_string())],
		)? == 1
	);

	// Clear the blocker: the next tick retries from purging and completes.
	std::fs::remove_file(workspace.as_str())?;
	tick_at(context(&db, &data_dir), later).await?;
	assert!(job(&db, "conversation", &conversation.to_string())?.is_none());
	assert_eq!(child_counts(&db, conversation)?, (0, 0, 0, 0));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM conversations WHERE id = ?1",
			&[DbValue::Text(conversation.to_string())],
		)?,
		0
	);
	Ok(())
}

#[tokio::test]
async fn finalize_transaction_rolls_back_on_a_midstep_database_failure() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-finalize-fault")?;
	let user = seed_user(&db, UserId::new());
	let conversation = seed_conversation(&db, user)?;
	seed_children(&db, user, conversation)?;
	delete_conversation(&db, user, conversation)?;

	let now = Utc::now();
	let cutoff = now + Duration::hours(25) - TRASH_RETENTION;
	let pending = job(&db, "conversation", &conversation.to_string())?
		.ok_or_else(|| Error::Database("missing purge job".to_string()))?;
	assert!(claim_conversation_job(&db, &pending, now, cutoff)?);

	// Inject a failure after messages/attachments/compactions were already
	// deleted inside the finalize transaction.
	db.execute(
		"CREATE TRIGGER fail_progress BEFORE DELETE ON memory_progress BEGIN SELECT RAISE(ABORT, 'injected'); END",
		vec![],
	)?;
	assert!(finalize_conversation(&db, &pending, conversation).is_err());
	assert_eq!(child_counts(&db, conversation)?, (1, 1, 1, 1));
	assert_eq!(
		db.count(
			"SELECT count(*) FROM conversations WHERE id = ?1",
			&[DbValue::Text(conversation.to_string())],
		)?,
		1
	);
	assert_eq!(
		job(&db, "conversation", &conversation.to_string())?.map(|job| job.state),
		Some(PurgeState::Purging)
	);

	// Remove the fault: the retry completes cleanly.
	db.execute("DROP TRIGGER fail_progress", vec![])?;
	tick_at(context(&db, &data_dir), now + Duration::hours(25)).await?;
	assert_eq!(child_counts(&db, conversation)?, (0, 0, 0, 0));
	assert!(job(&db, "conversation", &conversation.to_string())?.is_none());
	Ok(())
}

#[tokio::test]
async fn crash_after_workspace_removal_retries_the_finalize_step() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-workspace-crash")?;
	let user = seed_user(&db, UserId::new());
	let conversation = seed_conversation(&db, user)?;
	seed_children(&db, user, conversation)?;
	seed_workspace(&data_dir, user, conversation)?;
	delete_conversation(&db, user, conversation)?;

	let now = Utc::now();
	let cutoff = now + Duration::hours(25) - TRASH_RETENTION;
	let pending = job(&db, "conversation", &conversation.to_string())?
		.ok_or_else(|| Error::Database("missing purge job".to_string()))?;
	assert!(claim_conversation_job(&db, &pending, now, cutoff)?);
	let workspace = workspace_dir(&data_dir, user, conversation)?;
	remove_folder(&context(&db, &data_dir), user, workspace.as_ref())?;
	assert!(!std::path::Path::new(workspace.as_str()).exists());
	// The crash happened before the final row transaction: rows and job remain.
	assert_eq!(child_counts(&db, conversation)?, (1, 1, 1, 1));
	assert_eq!(
		job(&db, "conversation", &conversation.to_string())?.map(|job| job.state),
		Some(PurgeState::Purging)
	);

	// The next tick retries from purging; the absent workspace is not an error.
	tick_at(context(&db, &data_dir), now + Duration::hours(25)).await?;
	assert_eq!(child_counts(&db, conversation)?, (0, 0, 0, 0));
	assert!(job(&db, "conversation", &conversation.to_string())?.is_none());
	Ok(())
}

#[test]
fn bulk_delete_enqueues_jobs_and_bulk_restore_cancels_pending_jobs() -> Result<()> {
	let (db, _data_dir, _dir) = open_store("frammy-purge-test-bulk")?;
	let user = seed_user(&db, UserId::new());
	let first = seed_conversation(&db, user)?;
	let second = seed_conversation(&db, user)?;

	assert_eq!(
		crate::core::handlers::chat::conversations::delete_conversations_bulk(
			&db,
			user,
			&[first, second]
		)?,
		2
	);
	assert_eq!(
		job(&db, "conversation", &first.to_string())?.map(|job| job.state),
		Some(PurgeState::Pending)
	);
	assert_eq!(
		job(&db, "conversation", &second.to_string())?.map(|job| job.state),
		Some(PurgeState::Pending)
	);

	assert_eq!(restore_conversations_bulk(&db, user, &[first])?, 1);
	assert_eq!(
		job(&db, "conversation", &first.to_string())?.map(|job| job.state),
		Some(PurgeState::Cancelled)
	);
	assert_eq!(
		job(&db, "conversation", &second.to_string())?.map(|job| job.state),
		Some(PurgeState::Pending)
	);
	Ok(())
}

#[tokio::test]
async fn purge_cancels_and_waits_for_an_active_stream_before_removing_the_workspace() -> Result<()>
{
	let (db, data_dir, _dir) = open_store("frammy-purge-test-active-stream")?;
	let user = seed_user(&db, UserId::new());
	let conversation = seed_conversation(&db, user)?;
	seed_workspace(&data_dir, user, conversation)?;
	delete_conversation(&db, user, conversation)?;

	let ctx = context(&db, &data_dir);
	let hub = ctx.streams.start(conversation, user, 1)?;
	let watcher = Arc::clone(&hub);
	let stopper = tokio::spawn(async move {
		while !watcher.is_cancelled() {
			tokio::time::sleep(std::time::Duration::from_millis(1)).await;
		}
		watcher.finish_one();
	});

	let workspace = workspace_dir(&data_dir, user, conversation)?;
	tick_at(ctx, Utc::now() + Duration::hours(25)).await?;
	stopper.await.expect("stream stopper task");
	assert!(hub.is_cancelled());
	assert!(hub.is_completed());
	assert!(!std::path::Path::new(workspace.as_str()).exists());
	assert!(job(&db, "conversation", &conversation.to_string())?.is_none());
	Ok(())
}

#[tokio::test]
async fn artifact_and_project_folders_follow_the_retention_window() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-retention")?;
	let user = seed_user(&db, UserId::new());

	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new("Design")?,
			kind: ArtifactKind::Design,
		},
	)?;
	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;
	write_test_file(artifact_folder.as_ref().as_str(), "index.html", b"<h1>hi</h1>")?;
	delete_artifact(&db, user, artifact.id)?;
	assert!(std::path::Path::new(artifact_folder.as_ref().as_str()).exists());
	assert_eq!(
		job(&db, "artifact", &artifact.id.to_string())?.map(|job| job.state),
		Some(PurgeState::Pending)
	);

	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		CreateProjectPayload {
			title: ProjectTitle::try_new("Voorra")?,
			description: None,
			instruction: None,
		},
	)?;
	let project_folder = project_dir(&data_dir, user, project.id)?;
	write_test_file(project_folder.as_ref().as_str(), "brief.md", b"shared")?;
	delete_project(&db, user, project.id)?;
	assert!(std::path::Path::new(project_folder.as_ref().as_str()).exists());
	assert_eq!(
		job(&db, "project", &project.id.to_string())?.map(|job| job.state),
		Some(PurgeState::Pending)
	);

	// Inside the retention window both folders stay.
	tick_at(context(&db, &data_dir), Utc::now()).await?;
	assert!(std::path::Path::new(artifact_folder.as_ref().as_str()).exists());
	assert!(std::path::Path::new(project_folder.as_ref().as_str()).exists());

	// Past it, both folders and the artifact row/jobs go.
	tick_at(context(&db, &data_dir), Utc::now() + Duration::hours(25)).await?;
	assert!(!std::path::Path::new(artifact_folder.as_ref().as_str()).exists());
	assert!(!std::path::Path::new(project_folder.as_ref().as_str()).exists());
	assert_eq!(
		db.count(
			"SELECT count(*) FROM artifacts WHERE id = ?1",
			&[DbValue::Text(artifact.id.to_string())],
		)?,
		0
	);
	assert!(job(&db, "artifact", &artifact.id.to_string())?.is_none());
	assert!(job(&db, "project", &project.id.to_string())?.is_none());
	Ok(())
}

#[tokio::test]
async fn artifact_and_project_purge_quiesce_active_runs() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-artifact-project-stream")?;
	let user = seed_user(&db, UserId::new());

	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new("Design")?,
			kind: ArtifactKind::Design,
		},
	)?;
	let artifact_folder = artifact_dir(&data_dir, user, artifact.id)?;
	write_test_file(artifact_folder.as_ref().as_str(), "index.html", b"<h1>hi</h1>")?;
	delete_artifact(&db, user, artifact.id)?;

	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		CreateProjectPayload {
			title: ProjectTitle::try_new("Voorra")?,
			description: None,
			instruction: None,
		},
	)?;
	let project_folder = project_dir(&data_dir, user, project.id)?;
	write_test_file(project_folder.as_ref().as_str(), "brief.md", b"shared")?;
	delete_project(&db, user, project.id)?;

	let ctx = context(&db, &data_dir);
	let artifact_hub = ctx.streams.start(ConversationId::new(), user, 1)?;
	let project_hub = ctx.streams.start(ConversationId::new(), user, 1)?;
	let stopper = |hub: Arc<crate::core::handlers::chat::stream_hub::HubStream>| {
		tokio::spawn(async move {
			while !hub.is_cancelled() {
				tokio::time::sleep(std::time::Duration::from_millis(1)).await;
			}
			hub.finish_one();
		})
	};
	let artifact_stopper = stopper(Arc::clone(&artifact_hub));
	let project_stopper = stopper(Arc::clone(&project_hub));

	tick_at(ctx, Utc::now() + Duration::hours(25)).await?;
	artifact_stopper.await.expect("artifact stream stopper task");
	project_stopper.await.expect("project stream stopper task");

	assert!(artifact_hub.is_cancelled());
	assert!(artifact_hub.is_completed());
	assert!(project_hub.is_cancelled());
	assert!(project_hub.is_completed());
	assert!(!std::path::Path::new(artifact_folder.as_ref().as_str()).exists());
	assert!(!std::path::Path::new(project_folder.as_ref().as_str()).exists());
	Ok(())
}

#[test]
fn orphan_scanner_reaches_orphans_past_protected_entries() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-orphan-starvation")?;
	let user = seed_user(&db, UserId::new());
	let workspaces_root = format!("{}/{user}/workspaces", data_dir.as_str());
	std::fs::create_dir_all(&workspaces_root)?;
	// Non-UUID entries that sort before the orphan and would have filled the
	// old first-1000 inspection window.
	for index in 0..=1000 {
		std::fs::create_dir_all(format!("{workspaces_root}/a-{index:04}"))?;
	}
	let orphan_path = format!("{workspaces_root}/ffffffff-ffff-ffff-ffff-ffffffffffff");
	std::fs::create_dir_all(&orphan_path)?;

	scan_orphans(&context(&db, &data_dir), Utc::now() + Duration::hours(1))?;
	assert!(!std::path::Path::new(&orphan_path).exists());
	Ok(())
}

#[test]
fn failed_provisioning_compensates_the_new_folder() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-compensation")?;
	// A user id with no users row: the foreign key rejects the insert, so the
	// provisioned folder must be removed again.
	let ghost = UserId::new();

	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		ghost,
		CreateProjectPayload {
			title: ProjectTitle::try_new("Orphan")?,
			description: None,
			instruction: None,
		},
	);
	assert!(project.is_err());
	let projects_dir = format!("{}/{ghost}/projects", data_dir.as_str());
	if let Ok(entries) = std::fs::read_dir(&projects_dir) {
		assert_eq!(entries.count(), 0);
	}

	let artifact = create_artifact(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		ghost,
		CreateArtifactPayload {
			title: ArtifactTitle::try_new("Orphan")?,
			kind: ArtifactKind::Design,
		},
	);
	assert!(artifact.is_err());
	let artifacts_dir = format!("{}/{ghost}/artifacts", data_dir.as_str());
	if let Ok(entries) = std::fs::read_dir(&artifacts_dir) {
		assert_eq!(entries.count(), 0);
	}
	Ok(())
}

#[test]
fn orphan_scanner_respects_grace_db_state_and_symlinks() -> Result<()> {
	let (db, data_dir, dir) = open_store("frammy-purge-test-orphans")?;
	let user = seed_user(&db, UserId::new());

	// Unknown UUID-named folders in all three roots, plus a non-UUID entry.
	let orphan_workspace = ConversationId::new();
	let orphan_project = crate::core::models::project::projects::ProjectId::new();
	let orphan_artifact = crate::core::models::artifact::artifacts::ArtifactId::new();
	let workspace_rel = format!("{user}/workspaces/{orphan_workspace}");
	let project_rel = format!("{user}/projects/{orphan_project}");
	let artifact_rel = format!("{user}/artifacts/{orphan_artifact}");
	write_test_file(data_dir.as_str(), &format!("{workspace_rel}/notes.txt"), b"stale")?;
	write_test_file(data_dir.as_str(), &format!("{project_rel}/brief.md"), b"stale")?;
	write_test_file(data_dir.as_str(), &format!("{artifact_rel}/index.html"), b"stale")?;
	let manual_rel = format!("{user}/workspaces/manual");
	write_test_file(data_dir.as_str(), &format!("{manual_rel}/notes.txt"), b"keep")?;

	// A folder that still belongs to a conversation row, and a project folder
	// whose purge job is still pending, are kept.
	let live = seed_conversation(&db, user)?;
	let live_rel = format!("{user}/workspaces/{live}");
	write_test_file(data_dir.as_str(), &format!("{live_rel}/notes.txt"), b"live")?;
	let project = create_project(
		&db,
		&data_dir,
		&crate::core::models::config::StorageLimits::defaults(),
		user,
		CreateProjectPayload {
			title: ProjectTitle::try_new("Voorra")?,
			description: None,
			instruction: None,
		},
	)?;
	let project_rel_owned = format!("{user}/projects/{}", project.id);
	delete_project(&db, user, project.id)?;

	// A symlink entry is never followed or removed; its target stays.
	let outside = dir.child("outside")?;
	std::fs::write(outside.join("keep.txt"), b"outside")?;
	let link_name = ConversationId::new();
	let link_path = format!("{}/{user}/workspaces/{link_name}", data_dir.as_str());
	std::os::unix::fs::symlink(&outside, &link_path)?;

	// Before the grace period nothing is removed.
	scan_orphans(&context(&db, &data_dir), Utc::now() - Duration::hours(1))?;
	assert!(std::path::Path::new(&format!("{}/{workspace_rel}", data_dir.as_str())).exists());
	assert!(std::path::Path::new(&format!("{}/{project_rel}", data_dir.as_str())).exists());

	// After the grace period only the unknown, unprotected folders go.
	scan_orphans(&context(&db, &data_dir), Utc::now() + Duration::hours(1))?;
	assert!(!std::path::Path::new(&format!("{}/{workspace_rel}", data_dir.as_str())).exists());
	assert!(!std::path::Path::new(&format!("{}/{project_rel}", data_dir.as_str())).exists());
	assert!(!std::path::Path::new(&format!("{}/{artifact_rel}", data_dir.as_str())).exists());
	assert!(std::path::Path::new(&format!("{}/{live_rel}", data_dir.as_str())).exists());
	assert!(std::path::Path::new(&format!("{}/{manual_rel}", data_dir.as_str())).exists());
	assert!(std::path::Path::new(&format!("{}/{project_rel_owned}", data_dir.as_str())).exists());
	assert!(std::path::Path::new(&link_path).exists());
	assert!(outside.join("keep.txt").exists());
	Ok(())
}

#[tokio::test]
async fn cleanup_removes_stale_memory_bookkeeping_and_expired_session_rows() -> Result<()> {
	let (db, data_dir, _dir) = open_store("frammy-purge-test-cleanup")?;
	let user = seed_user(&db, UserId::new());
	let now = Utc::now();
	let now_text = now.to_rfc3339();

	// Live memory file + stale compaction row (deleted file), plus a row for a
	// live file that must survive.
	let memory_root = memories::memories_dir(&data_dir, user)?;
	write_test_file(memory_root.as_str(), "profile.md", b"Name: Sam")?;
	write_test_file(memory_root.as_str(), "topics/live.md", b"live")?;
	db.execute(
		schemas::MEMORY_COMPACTIONS_UPSERT,
		vec![
			DbValue::Text(user.to_string()),
			DbValue::Text("topics/live.md".to_string()),
			DbValue::Text(now_text.clone()),
			DbValue::Integer(4),
			DbValue::Integer(1),
		],
	)?;
	db.execute(
		schemas::MEMORY_COMPACTIONS_UPSERT,
		vec![
			DbValue::Text(user.to_string()),
			DbValue::Text("topics/gone.md".to_string()),
			DbValue::Text(now_text.clone()),
			DbValue::Integer(4),
			DbValue::Integer(1),
		],
	)?;

	// An orphaned memory progress cursor (foreign keys off for the fixture).
	let conversation = seed_conversation(&db, user)?;
	db.execute(
		schemas::MEMORY_PROGRESS_UPSERT,
		vec![
			DbValue::Text(conversation.to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text(ChatMessageId::new().to_string()),
			DbValue::Text(now_text.clone()),
			DbValue::Text(now_text.clone()),
		],
	)?;
	db.execute("PRAGMA foreign_keys = OFF", vec![])?;
	db.execute(
		"DELETE FROM conversations WHERE id = ?1",
		vec![DbValue::Text(conversation.to_string())],
	)?;
	db.execute("PRAGMA foreign_keys = ON", vec![])?;

	// Expired and live sessions plus an expired standalone refresh token.
	let expired = now - Duration::hours(1);
	let future = now + Duration::hours(1);
	db.execute(
		schemas::SESSIONS_INSERT,
		vec![
			DbValue::Text(uuid::Uuid::new_v4().to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Integer(0),
			DbValue::Text(expired.to_rfc3339()),
			DbValue::Text(expired.to_rfc3339()),
			DbValue::Text(now_text.clone()),
		],
	)?;
	let live_session = uuid::Uuid::new_v4().to_string();
	db.execute(
		schemas::SESSIONS_INSERT,
		vec![
			DbValue::Text(live_session.clone()),
			DbValue::Text(user.to_string()),
			DbValue::Integer(0),
			DbValue::Text(future.to_rfc3339()),
			DbValue::Text(future.to_rfc3339()),
			DbValue::Text(now_text.clone()),
		],
	)?;
	db.execute(
		schemas::REFRESH_TOKENS_INSERT,
		vec![
			DbValue::Text(uuid::Uuid::new_v4().to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text("expired-hash".to_string()),
			DbValue::Text(expired.to_rfc3339()),
			DbValue::Text(now_text.clone()),
			DbValue::Integer(0),
			DbValue::Null,
		],
	)?;
	db.execute(
		schemas::REFRESH_TOKENS_INSERT,
		vec![
			DbValue::Text(uuid::Uuid::new_v4().to_string()),
			DbValue::Text(user.to_string()),
			DbValue::Text("live-hash".to_string()),
			DbValue::Text(future.to_rfc3339()),
			DbValue::Text(now_text),
			DbValue::Integer(0),
			DbValue::Text(live_session.clone()),
		],
	)?;

	// Expired and live invites.
	db.execute(
		schemas::WHITELIST_INVITE_UPSERT,
		vec![
			DbValue::Text("expired@example.com".to_string()),
			DbValue::Text("expired-invite-hash".to_string()),
			DbValue::Text(expired.to_rfc3339()),
		],
	)?;
	db.execute(
		schemas::WHITELIST_INVITE_UPSERT,
		vec![
			DbValue::Text("live@example.com".to_string()),
			DbValue::Text("live-invite-hash".to_string()),
			DbValue::Text(future.to_rfc3339()),
		],
	)?;

	let ctx = context(&db, &data_dir);
	tick_at(ctx, now).await?;

	assert_eq!(
		db.count(
			"SELECT count(*) FROM memory_compactions WHERE user_id = ?1 AND path = ?2",
			&[DbValue::Text(user.to_string()), DbValue::Text("topics/gone.md".to_string())],
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM memory_compactions WHERE user_id = ?1 AND path = ?2",
			&[DbValue::Text(user.to_string()), DbValue::Text("topics/live.md".to_string())],
		)?,
		1
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM memory_progress WHERE conversation_id = ?1",
			&[DbValue::Text(conversation.to_string())]
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE expires_at < ?1",
			&[DbValue::Text(now.to_rfc3339())]
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM whitelist WHERE email = ?1",
			&[DbValue::Text("expired@example.com".to_string())],
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM whitelist WHERE email = ?1",
			&[DbValue::Text("live@example.com".to_string())],
		)?,
		1
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM user_sessions WHERE id = ?1",
			&[DbValue::Text(live_session)]
		)?,
		1
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM refresh_tokens WHERE token_hash = ?1",
			&[DbValue::Text("expired-hash".to_string())]
		)?,
		0
	);
	assert_eq!(
		db.count(
			"SELECT count(*) FROM refresh_tokens WHERE token_hash = ?1",
			&[DbValue::Text("live-hash".to_string())]
		)?,
		1
	);
	Ok(())
}

#[test]
fn stale_job_cleanup_prunes_task_runs_past_retention() -> Result<()> {
	let (db, _data_dir, _dir) = open_store("frammy-purge-test-run-prune")?;
	let user = seed_user(&db, UserId::new());
	let old = (Utc::now() - TASK_RUNS_RETENTION - Duration::hours(1)).to_rfc3339();
	let fresh = Utc::now().to_rfc3339();
	for ran_at in [old, fresh] {
		db.execute(
			schemas::TASK_RUNS_INSERT,
			vec![
				DbValue::Text("purge".to_string()),
				DbValue::Text(user.to_string()),
				DbValue::Text(ran_at),
				DbValue::Text("memory trash".to_string()),
				DbValue::Null,
			],
		)?;
	}

	cleanup_stale_jobs(&db)?;

	let remaining: i64 = db.count("SELECT count(*) FROM task_runs", &[])?;
	assert_eq!(remaining, 1);
	Ok(())
}
