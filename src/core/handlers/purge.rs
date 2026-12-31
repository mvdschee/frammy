use crate::{
	Error, Result,
	core::{
		handlers::{
			artifact::artifacts as artifact_handlers,
			chat::{
				attachments, conversations as core_chat,
				stream_hub::{STREAM_CANCEL_WAIT, StreamRegistry},
			},
			filesystem::{self, ConfinedDir, EntryKind},
			memory::memories,
			project::projects as project_handlers,
			storage::UserStorage,
			tasks::{record_failure, record_success},
		},
		models::{
			artifact::artifacts::ArtifactId,
			auth::{UserId, UserRow},
			chat::conversations::{Conversation, ConversationId},
			config::{DataDir, StorageLimits},
			filesystem::{RelativePath, SafePath},
			lifecycle::{PurgeGeneration, PurgeJob, PurgeState, PurgeTarget},
			memory::memory_extraction::MemoryCompaction,
			project::projects::ProjectId,
			tasks::{TaskDetail, TaskName},
		},
	},
	repository::{
		db::{Database, DbValue},
		schemas,
	},
};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, params_from_iter};
use std::{collections::HashSet, sync::Arc};

/// How long deleted data survives the 15-second undo window: the frontend
/// toast is the offer, this retention is the safety margin behind it. The
/// same window applies to soft-deleted artifacts and deleted project folders.
pub(crate) const TRASH_RETENTION: Duration = Duration::hours(24);
/// One purge pass per hour; the retention is 24 hours, so the slack is fine.
pub const PURGE_TASK_INTERVAL_SECS: u64 = 60 * 60;
/// How long background task run rows stay in the admin's run log.
pub const TASK_RUNS_RETENTION: Duration = Duration::days(30);
/// Unknown folders younger than this are left alone; the scanner rechecks the
/// store before removing older ones.
const ORPHAN_GRACE: Duration = Duration::hours(24);
/// Most orphan folders one scan may remove per account directory. Every entry
/// is inspected (within the account's entry quota), so protected entries at the
/// start of listing cannot starve later orphans; repeated ticks continue the
/// removals.
const ORPHAN_MAX_REMOVALS_PER_SCAN: usize = 1000;

pub struct PurgeContext {
	pub db: Arc<Database>,
	pub data_dir: Arc<DataDir>,
	/// Boot-time storage limits, threaded from the job context so purge
	/// writers enforce the operator's quotas.
	pub limits: Arc<StorageLimits>,
	pub streams: Arc<StreamRegistry>,
}

/// Enqueues (or re-enqueues) one target's durable purge job inside the
/// caller's transaction with a fresh generation token.
pub(crate) fn enqueue_purge_job(
	tx: &Connection,
	target: PurgeTarget,
	user_id: UserId,
	generation: PurgeGeneration,
	now: DateTime<Utc>,
) -> Result<()> {
	let inserted = tx.execute(
		schemas::PURGE_JOB_ENQUEUE,
		params_from_iter(vec![
			DbValue::Text(target.kind().to_string()),
			DbValue::Text(target.id()),
			DbValue::Text(user_id.to_string()),
			DbValue::Text(generation.to_string()),
			DbValue::Text(now.to_rfc3339()),
		]),
	)?;
	if inserted != 1 {
		return Err(Error::Database("purge job could not be enqueued".to_string()));
	}
	Ok(())
}

/// Removes a freshly provisioned folder whose row insert failed; a failed
/// compensation is left for the orphan scanner.
pub(crate) fn compensate_folder(storage: &UserStorage, folder: &RelativePath) {
	if let Err(e) = storage.with_lock(|guard| guard.delete_dir_tree(folder)) {
		tracing::warn!("compensate provisioned folder: {}", e.label());
	}
}

/// One purge pass: durable conversation/artifact/project jobs, expired memory
/// trash, unsent attachments, stale memory bookkeeping, expired sessions and
/// stale job rows, then the grace-period orphan folder scan.
pub async fn tick(ctx: PurgeContext) -> Result<()> {
	tick_at(ctx, Utc::now()).await
}

/// [`tick`] at an explicit clock (tests advance it to exercise retention).
pub async fn tick_at(ctx: PurgeContext, now: DateTime<Utc>) -> Result<()> {
	let cutoff = now - TRASH_RETENTION;

	if let Err(e) = purge_conversation_jobs(&ctx, now, cutoff).await {
		tracing::warn!("purge conversation jobs: {}", e.label());
	}
	if let Err(e) = purge_artifact_jobs(&ctx, now, cutoff).await {
		tracing::warn!("purge artifact jobs: {}", e.label());
	}
	if let Err(e) = purge_project_jobs(&ctx, now, cutoff).await {
		tracing::warn!("purge project jobs: {}", e.label());
	}

	let users: Vec<UserRow> = ctx.db.get_records(schemas::USERS_LIST, vec![])?;
	let mut pending_removed = 0usize;

	for user in users {
		if let Err(e) = UserStorage::for_user(&ctx.data_dir, user.id, &ctx.limits)
			.and_then(|storage| memories::purge_expired_trash(&storage, cutoff))
		{
			tracing::warn!("memory trash purge (user {}): {}", user.email.redacted(), e.label());
			record_failure(
				&ctx.db,
				TaskName::Purge,
				user.id,
				TaskDetail::new("memory trash"),
				e.label(),
			);
		}

		if let Err(e) = cleanup_memory_bookkeeping(&ctx.db, &ctx.data_dir, user.id) {
			tracing::warn!(
				"memory bookkeeping cleanup (user {}): {}",
				user.email.redacted(),
				e.label()
			);
			record_failure(
				&ctx.db,
				TaskName::Purge,
				user.id,
				TaskDetail::new("memory bookkeeping"),
				e.label(),
			);
		}

		let conversations: Vec<Conversation> = match ctx.db.get_records(
			schemas::CONVERSATIONS_LIST_BY_USER,
			vec![DbValue::Text(user.id.to_string())],
		) {
			Ok(list) => list,
			Err(e) => {
				tracing::warn!(
					"pending attachment sweep (user {}): {}",
					user.email.redacted(),
					e.label()
				);
				record_failure(
					&ctx.db,
					TaskName::Purge,
					user.id,
					TaskDetail::new("pending attachments"),
					e.label(),
				);
				continue;
			},
		};

		let mut user_removed = 0usize;
		for conversation in conversations {
			match attachments::sweep_pending(
				&ctx.data_dir,
				&ctx.limits,
				user.id,
				conversation.id,
				cutoff,
			) {
				Ok(removed) => user_removed += removed,
				Err(e) => {
					tracing::warn!(
						"pending attachment sweep (conversation {}): {}",
						conversation.id,
						e.label()
					);
					record_failure(
						&ctx.db,
						TaskName::Purge,
						user.id,
						TaskDetail::new(format!("pending attachments {}", conversation.id)),
						e.label(),
					);
				},
			}
		}
		if user_removed > 0 {
			record_success(
				&ctx.db,
				TaskName::Purge,
				user.id,
				TaskDetail::new(format!("removed {user_removed} pending attachment(s)")),
			);
		}
		pending_removed += user_removed;
	}
	if pending_removed > 0 {
		tracing::info!("purge: removed {pending_removed} unsent attachment(s)");
	}

	if let Err(e) = cleanup_expired_sessions(&ctx.db, now) {
		tracing::warn!("expired session cleanup: {}", e.label());
	}
	if let Err(e) = cleanup_stale_jobs(&ctx.db) {
		tracing::warn!("stale job cleanup: {}", e.label());
	}
	if let Err(e) = scan_orphans(&ctx, now - ORPHAN_GRACE) {
		tracing::warn!("orphan folder scan: {}", e.label());
	}
	Ok(())
}

// --- Durable conversation purge jobs ---

async fn purge_conversation_jobs(
	ctx: &PurgeContext,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<()> {
	let jobs: Vec<PurgeJob> = ctx.db.get_records(
		schemas::PURGE_JOBS_DUE_CONVERSATIONS,
		vec![DbValue::Text(cutoff.to_rfc3339())],
	)?;
	for job in jobs {
		let PurgeTarget::Conversation(conversation_id) = job.target else {
			continue;
		};
		let _lock = ctx.streams.lock_conversation(conversation_id).await;
		if let Err(e) = purge_conversation_job(ctx, &job, conversation_id, now, cutoff).await {
			tracing::warn!("purge conversation {}: {}", conversation_id, e.label());
		}
	}
	Ok(())
}

async fn purge_conversation_job(
	ctx: &PurgeContext,
	job: &PurgeJob,
	conversation_id: ConversationId,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<()> {
	if !claim_conversation_job(&ctx.db, job, now, cutoff)? {
		return Ok(());
	}
	if !ctx.streams.cancel_and_wait(conversation_id, job.user_id, STREAM_CANCEL_WAIT).await {
		tracing::warn!("purge conversation {}: active stream did not stop", conversation_id);
		fail_job(&ctx.db, job, "stream active", now)?;
		return Ok(());
	}
	let folder = match core_chat::workspace_dir(&ctx.data_dir, job.user_id, conversation_id) {
		Ok(folder) => folder,
		Err(e) => {
			fail_job(&ctx.db, job, e.label(), now)?;
			return Ok(());
		},
	};
	if let Err(e) = remove_folder(ctx, job.user_id, folder.as_ref()) {
		tracing::warn!("purge workspace (conversation {}): {}", conversation_id, e.label());
		fail_job(&ctx.db, job, e.label(), now)?;
		return Ok(());
	}
	if let Err(e) = finalize_conversation(&ctx.db, job, conversation_id) {
		tracing::warn!("purge rows (conversation {}): {}", conversation_id, e.label());
		fail_job(&ctx.db, job, e.label(), now)?;
		return Ok(());
	}
	record_purge_success(&ctx.db, job);
	Ok(())
}

fn claim_conversation_job(
	db: &Database,
	job: &PurgeJob,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<bool> {
	let updated = db.execute(
		schemas::PURGE_JOB_CLAIM_CONVERSATION,
		vec![
			DbValue::Text(job.target.id()),
			DbValue::Text(job.user_id.to_string()),
			DbValue::Text(job.generation.to_string()),
			DbValue::Text(now.to_rfc3339()),
			DbValue::Text(cutoff.to_rfc3339()),
		],
	)?;
	Ok(updated == 1)
}

fn finalize_conversation(
	db: &Database,
	job: &PurgeJob,
	conversation_id: ConversationId,
) -> Result<()> {
	db.with_immediate_transaction(|tx| {
		verify_claimed_job(tx, job)?;
		let params = || {
			vec![DbValue::Text(conversation_id.to_string()), DbValue::Text(job.user_id.to_string())]
		};
		tx.execute(schemas::ATTACHMENTS_PURGE_BY_CONVERSATION, params_from_iter(params()))?;
		tx.execute(schemas::MESSAGES_PURGE_BY_CONVERSATION, params_from_iter(params()))?;
		tx.execute(schemas::COMPACTIONS_PURGE_BY_CONVERSATION, params_from_iter(params()))?;
		tx.execute(schemas::MEMORY_PROGRESS_PURGE_BY_CONVERSATION, params_from_iter(params()))?;
		let deleted = tx.execute(schemas::CONVERSATIONS_PURGE_ONE, params_from_iter(params()))?;
		if deleted > 1 {
			return Err(Error::Database("purge matched multiple conversations".to_string()));
		}
		delete_claimed_job(tx, job)
	})
}

// --- Durable artifact purge jobs ---

async fn purge_artifact_jobs(
	ctx: &PurgeContext,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<()> {
	let jobs: Vec<PurgeJob> = ctx
		.db
		.get_records(schemas::PURGE_JOBS_DUE_ARTIFACTS, vec![DbValue::Text(cutoff.to_rfc3339())])?;
	for job in jobs {
		let PurgeTarget::Artifact(artifact_id) = job.target else {
			continue;
		};
		if let Err(e) = purge_artifact_job(ctx, &job, artifact_id, now, cutoff).await {
			tracing::warn!("purge artifact {}: {}", artifact_id, e.label());
		}
	}
	Ok(())
}

async fn purge_artifact_job(
	ctx: &PurgeContext,
	job: &PurgeJob,
	artifact_id: ArtifactId,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<()> {
	if !claim_artifact_job(&ctx.db, job, now, cutoff)? {
		return Ok(());
	}
	if !ctx.streams.cancel_user_runs_and_wait(job.user_id, STREAM_CANCEL_WAIT).await {
		tracing::warn!("purge artifact {}: active runs did not stop", artifact_id);
		fail_job(&ctx.db, job, "stream active", now)?;
		return Ok(());
	}
	let folder = match artifact_handlers::artifact_dir(&ctx.data_dir, job.user_id, artifact_id) {
		Ok(folder) => folder,
		Err(e) => {
			fail_job(&ctx.db, job, e.label(), now)?;
			return Ok(());
		},
	};
	if let Err(e) = remove_folder(ctx, job.user_id, folder.as_ref()) {
		tracing::warn!("purge artifact folder {}: {}", artifact_id, e.label());
		fail_job(&ctx.db, job, e.label(), now)?;
		return Ok(());
	}
	if let Err(e) = finalize_artifact(&ctx.db, job, artifact_id) {
		tracing::warn!("purge artifact rows {}: {}", artifact_id, e.label());
		fail_job(&ctx.db, job, e.label(), now)?;
		return Ok(());
	}
	record_purge_success(&ctx.db, job);
	Ok(())
}

fn claim_artifact_job(
	db: &Database,
	job: &PurgeJob,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<bool> {
	let updated = db.execute(
		schemas::PURGE_JOB_CLAIM_ARTIFACT,
		vec![
			DbValue::Text(job.target.id()),
			DbValue::Text(job.user_id.to_string()),
			DbValue::Text(job.generation.to_string()),
			DbValue::Text(now.to_rfc3339()),
			DbValue::Text(cutoff.to_rfc3339()),
		],
	)?;
	Ok(updated == 1)
}

fn finalize_artifact(db: &Database, job: &PurgeJob, artifact_id: ArtifactId) -> Result<()> {
	db.with_immediate_transaction(|tx| {
		verify_claimed_job(tx, job)?;
		let deleted = tx.execute(
			schemas::ARTIFACTS_PURGE_ONE,
			params_from_iter(vec![
				DbValue::Text(artifact_id.to_string()),
				DbValue::Text(job.user_id.to_string()),
			]),
		)?;
		if deleted > 1 {
			return Err(Error::Database("purge matched multiple artifacts".to_string()));
		}
		delete_claimed_job(tx, job)
	})
}

// --- Durable project folder purge jobs ---

async fn purge_project_jobs(
	ctx: &PurgeContext,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<()> {
	let jobs: Vec<PurgeJob> = ctx
		.db
		.get_records(schemas::PURGE_JOBS_DUE_PROJECTS, vec![DbValue::Text(cutoff.to_rfc3339())])?;
	for job in jobs {
		let PurgeTarget::Project(project_id) = job.target else {
			continue;
		};
		if let Err(e) = purge_project_job(ctx, &job, project_id, now, cutoff).await {
			tracing::warn!("purge project {}: {}", project_id, e.label());
		}
	}
	Ok(())
}

async fn purge_project_job(
	ctx: &PurgeContext,
	job: &PurgeJob,
	project_id: ProjectId,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<()> {
	if !claim_project_job(&ctx.db, job, now, cutoff)? {
		return Ok(());
	}
	if !ctx.streams.cancel_user_runs_and_wait(job.user_id, STREAM_CANCEL_WAIT).await {
		tracing::warn!("purge project {}: active runs did not stop", project_id);
		fail_job(&ctx.db, job, "stream active", now)?;
		return Ok(());
	}
	let folder = match project_handlers::project_dir(&ctx.data_dir, job.user_id, project_id) {
		Ok(folder) => folder,
		Err(e) => {
			fail_job(&ctx.db, job, e.label(), now)?;
			return Ok(());
		},
	};
	if let Err(e) = remove_folder(ctx, job.user_id, folder.as_ref()) {
		tracing::warn!("purge project folder {}: {}", project_id, e.label());
		fail_job(&ctx.db, job, e.label(), now)?;
		return Ok(());
	}
	if let Err(e) = finalize_project(&ctx.db, job) {
		tracing::warn!("purge project job {}: {}", project_id, e.label());
		fail_job(&ctx.db, job, e.label(), now)?;
		return Ok(());
	}
	record_purge_success(&ctx.db, job);
	Ok(())
}

fn claim_project_job(
	db: &Database,
	job: &PurgeJob,
	now: DateTime<Utc>,
	cutoff: DateTime<Utc>,
) -> Result<bool> {
	let updated = db.execute(
		schemas::PURGE_JOB_CLAIM_PROJECT,
		vec![
			DbValue::Text(job.target.id()),
			DbValue::Text(job.generation.to_string()),
			DbValue::Text(now.to_rfc3339()),
			DbValue::Text(cutoff.to_rfc3339()),
		],
	)?;
	Ok(updated == 1)
}

fn finalize_project(db: &Database, job: &PurgeJob) -> Result<()> {
	db.with_immediate_transaction(|tx| {
		verify_claimed_job(tx, job)?;
		delete_claimed_job(tx, job)
	})
}

// --- Shared purge job helpers ---

fn verify_claimed_job(tx: &Connection, job: &PurgeJob) -> Result<()> {
	let current = find_job_tx(tx, job.target)?
		.ok_or_else(|| Error::Conflict("purge job no longer exists".to_string()))?;
	if current.generation != job.generation
		|| current.state != PurgeState::Purging
		|| current.user_id != job.user_id
	{
		return Err(Error::Conflict("stale purge job".to_string()));
	}
	Ok(())
}

/// Deletes the claimed job row; requires the claimed generation and state, so
/// a stale worker can never remove a newer job for the same target.
fn delete_claimed_job(tx: &Connection, job: &PurgeJob) -> Result<()> {
	let removed = tx.execute(
		schemas::PURGE_JOB_DELETE_CLAIMED,
		params_from_iter(vec![
			DbValue::Text(job.target.kind().to_string()),
			DbValue::Text(job.target.id()),
			DbValue::Text(job.user_id.to_string()),
			DbValue::Text(job.generation.to_string()),
		]),
	)?;
	if removed != 1 {
		return Err(Error::Database("purge job was not removed".to_string()));
	}
	Ok(())
}

fn find_job_tx(tx: &Connection, target: PurgeTarget) -> Result<Option<PurgeJob>> {
	let mut stmt = tx.prepare(schemas::PURGE_JOB_FIND)?;
	let mut rows = stmt.query(params_from_iter(vec![
		DbValue::Text(target.kind().to_string()),
		DbValue::Text(target.id()),
	]))?;
	match rows.next()? {
		Some(row) => Ok(Some(PurgeJob::try_from(row)?)),
		None => Ok(None),
	}
}

fn fail_job(db: &Database, job: &PurgeJob, label: &'static str, now: DateTime<Utc>) -> Result<()> {
	db.execute(
		schemas::PURGE_JOB_FAIL,
		vec![
			DbValue::Text(job.target.kind().to_string()),
			DbValue::Text(job.target.id()),
			DbValue::Text(job.generation.to_string()),
			DbValue::Text(label.to_string()),
			DbValue::Text(now.to_rfc3339()),
		],
	)?;
	record_failure(
		db,
		TaskName::Purge,
		job.user_id,
		TaskDetail::new(format!("{} {}", job.target.kind(), job.target.id())),
		label,
	);
	Ok(())
}

/// Logs a purge job that reached final deletion.
fn record_purge_success(db: &Database, job: &PurgeJob) {
	record_success(
		db,
		TaskName::Purge,
		job.user_id,
		TaskDetail::new(format!("{} {}", job.target.kind(), job.target.id())),
	);
}

/// Removes one account-owned folder under the shared storage lock; a missing
/// folder is already the goal.
fn remove_folder(ctx: &PurgeContext, user_id: UserId, folder: &SafePath) -> Result<()> {
	let storage = UserStorage::for_user(&ctx.data_dir, user_id, &ctx.limits)?;
	let relative = storage.relative_to(folder)?;
	storage.with_lock(|guard| {
		// A missing folder (including missing parent roots) is already the goal.
		if guard.dir().exists(&relative)? {
			guard.delete_dir_tree(&relative)
		} else {
			Ok(())
		}
	})
}

// --- Lifecycle cleanup ---

fn cleanup_memory_bookkeeping(db: &Database, data_dir: &DataDir, user_id: UserId) -> Result<()> {
	let root = memories::memories_dir(data_dir, user_id)?;
	let files = memories::list_memory_files(&root)?;
	let live: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
	let rows: Vec<MemoryCompaction> = db.get_records(
		schemas::MEMORY_COMPACTIONS_LIST_BY_USER,
		vec![DbValue::Text(user_id.to_string())],
	)?;
	for row in rows {
		if !live.contains(row.path.as_str()) {
			db.execute(
				schemas::MEMORY_COMPACTIONS_DELETE,
				vec![DbValue::Text(user_id.to_string()), DbValue::Text(row.path)],
			)?;
		}
	}
	db.execute(schemas::MEMORY_PROGRESS_DELETE_MISSING, vec![DbValue::Text(user_id.to_string())])?;
	Ok(())
}

fn cleanup_expired_sessions(db: &Database, now: DateTime<Utc>) -> Result<()> {
	let now = now.to_rfc3339();
	db.execute(schemas::SESSIONS_PURGE_EXPIRED, vec![DbValue::Text(now.clone())])?;
	db.execute(schemas::REFRESH_TOKENS_PURGE_EXPIRED, vec![DbValue::Text(now.clone())])?;
	db.execute(schemas::WHITELIST_PURGE_EXPIRED, vec![DbValue::Text(now.clone())])?;
	db.execute(schemas::PASSWORD_RESET_TOKENS_PURGE_EXPIRED, vec![DbValue::Text(now)])?;
	Ok(())
}

fn cleanup_stale_jobs(db: &Database) -> Result<()> {
	db.execute(schemas::PURGE_JOBS_DELETE_MISSING_CONVERSATIONS, vec![])?;
	db.execute(schemas::PURGE_JOBS_DELETE_MISSING_ARTIFACTS, vec![])?;
	db.execute(schemas::PURGE_JOBS_DELETE_CANCELLED, vec![])?;
	db.execute(schemas::MEMORY_PROGRESS_DELETE_MISSING_ALL, vec![])?;
	db.execute(
		schemas::TASK_RUNS_PRUNE,
		vec![DbValue::Text((Utc::now() - TASK_RUNS_RETENTION).to_rfc3339())],
	)?;
	Ok(())
}

// --- Grace-period orphan folder scanner ---

#[derive(Clone, Copy)]
enum OrphanKind {
	Workspace,
	Project,
	Artifact,
}

impl OrphanKind {
	const ALL: [Self; 3] = [Self::Workspace, Self::Project, Self::Artifact];

	const fn dir_name(self) -> &'static str {
		match self {
			Self::Workspace => "workspaces",
			Self::Project => "projects",
			Self::Artifact => "artifacts",
		}
	}

	const fn job_kind(self) -> &'static str {
		match self {
			Self::Workspace => "conversation",
			Self::Project => "project",
			Self::Artifact => "artifact",
		}
	}

	fn valid_id(self, id: &str) -> bool {
		match self {
			Self::Workspace => ConversationId::parse(id).is_ok(),
			Self::Project => ProjectId::parse(id).is_ok(),
			Self::Artifact => ArtifactId::parse(id).is_ok(),
		}
	}

	fn row_exists(self, db: &Database, id: &str) -> Result<bool> {
		let sql = match self {
			Self::Workspace => schemas::CONVERSATIONS_EXISTS_BY_ID,
			Self::Project => schemas::PROJECTS_EXISTS_BY_ID,
			Self::Artifact => schemas::ARTIFACTS_EXISTS_BY_ID,
		};
		Ok(db.count(sql, &[DbValue::Text(id.to_string())])? > 0)
	}
}

/// Scans every account's workspace/project/artifact folders for entries that
/// belong to no store row and no active purge job, and removes only those
/// whose folder mtime predates `cutoff` (the grace period). The store is
/// rechecked immediately before each removal; symlinks and non-directories
/// are never followed or removed.
pub fn scan_orphans(ctx: &PurgeContext, cutoff: DateTime<Utc>) -> Result<()> {
	let users: Vec<UserRow> = ctx.db.get_records(schemas::USERS_LIST, vec![])?;
	for user in users {
		let actor = user.email.redacted();
		let root = match filesystem::user_root(&ctx.data_dir, user.id) {
			Ok(root) => root,
			Err(e) => {
				tracing::warn!("orphan scan user {}: {}", actor, e.label());
				continue;
			},
		};
		let user_dir = match ConfinedDir::try_open_trusted(&root) {
			Ok(Some(dir)) => dir,
			Ok(None) => continue,
			Err(e) => {
				tracing::warn!("orphan scan user {}: {}", actor, e.label());
				continue;
			},
		};
		for kind in OrphanKind::ALL {
			if let Err(e) = scan_orphans_in(ctx, user.id, &actor, &user_dir, kind, cutoff) {
				tracing::warn!("orphan scan (user {}, {}): {}", actor, kind.dir_name(), e.label());
			}
		}
	}
	Ok(())
}

fn scan_orphans_in(
	ctx: &PurgeContext,
	user_id: UserId,
	actor: &str,
	user_dir: &ConfinedDir,
	kind: OrphanKind,
	cutoff: DateTime<Utc>,
) -> Result<()> {
	let base = RelativePath::try_new(kind.dir_name())?;
	if !user_dir.exists(&base)? {
		return Ok(());
	}
	let listing = user_dir.open_dir(&base)?.entries()?;
	let mut removed = 0usize;
	for entry in listing {
		if removed >= ORPHAN_MAX_REMOVALS_PER_SCAN {
			break;
		}
		if entry.kind != EntryKind::Dir {
			continue;
		}
		let name = entry.name.as_str();
		if !kind.valid_id(name) {
			continue;
		}
		let folder = base.join(&entry.name)?;
		let modified = match user_dir.metadata(&folder).and_then(|meta| meta.modified()) {
			Ok(modified) => modified,
			Err(_) => continue,
		};
		if modified >= cutoff {
			continue;
		}
		// Recheck the store immediately before removal: a row or an active
		// purge job keeps the folder.
		if kind.row_exists(&ctx.db, name)? || purge_job_exists(&ctx.db, kind, name)? {
			continue;
		}
		let storage = match UserStorage::for_user(&ctx.data_dir, user_id, &ctx.limits) {
			Ok(storage) => storage,
			Err(e) => {
				tracing::warn!("orphan scan storage (user {}): {}", actor, e.label());
				continue;
			},
		};
		match storage.with_lock(|guard| guard.delete_dir_tree(&folder)) {
			Ok(()) => {
				removed += 1;
				tracing::info!("orphan scanner removed {} ({})", name, kind.dir_name())
			},
			Err(e) => tracing::warn!("orphan folder ({}): {}", name, e.label()),
		}
	}
	Ok(())
}

fn purge_job_exists(db: &Database, kind: OrphanKind, id: &str) -> Result<bool> {
	Ok(db.count(
		schemas::PURGE_JOB_EXISTS,
		&[DbValue::Text(kind.job_kind().to_string()), DbValue::Text(id.to_string())],
	)? > 0)
}

#[cfg(test)]
#[path = "purge.test.rs"]
mod tests;
