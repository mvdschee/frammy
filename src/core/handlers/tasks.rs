//! Background tasks: the long-running periodic jobs spawned once at startup,
//! and the run log the admin reads back. One tokio task per job, each with
//! its own interval; a job's failure is logged and the loop continues — a
//! bad tick never stops the worker.

use crate::{
	Error, Result,
	core::{
		handlers::{
			auth::redacted_email,
			chat::{
				compaction::{COMPACTION_TASK_INTERVAL_SECS, CompactionContext, tick},
				stream_hub::{STREAM_SWEEP_INTERVAL_SECS, StreamRegistry},
			},
			memory::memory_extract::{
				MEMORY_TASK_INTERVAL_SECS, MemoryContext, tick as memory_tick,
			},
			purge::{PURGE_TASK_INTERVAL_SECS, PurgeContext, tick as purge_tick},
		},
		models::{
			auth::UserId,
			config::{DataDir, LocalModelsUrl, StorageLimits},
			tasks::{AdminTaskRuns, TaskDetail, TaskName, TaskRun, TaskTick},
		},
	},
	repository::{
		cache::CacheRepository,
		db::{Database, DbValue},
		schemas,
	},
};
use std::{
	future::Future,
	pin::Pin,
	sync::{Arc, Mutex},
	time::Duration,
};
use tokio::{sync::Notify, time::sleep};

/// Longest error label a run row keeps (the same cap as memory runs).
const TASK_ERROR_MAX_CHARS: usize = 500;

// --- Tick status ---

/// Every job's last tick, in registration order. In memory only: a restart
/// resets it, which is fine for "is this job alive" questions.
static TICKS: Mutex<Vec<TaskTick>> = Mutex::new(Vec::new());

/// The last tick of every registered job, for the admin response.
pub fn tick_statuses() -> Vec<TaskTick> {
	TICKS.lock().map(|ticks| ticks.clone()).unwrap_or_default()
}

fn update_tick(name: &'static str, change: impl FnOnce(&mut TaskTick)) {
	let Ok(mut ticks) = TICKS.lock() else {
		return;
	};
	match ticks.iter().position(|tick| tick.name == name) {
		Some(index) => change(&mut ticks[index]),
		None => {
			let mut tick = TaskTick {
				name,
				..TaskTick::default()
			};
			change(&mut tick);
			ticks.push(tick);
		},
	}
}

fn note_tick_started(name: &'static str) {
	update_tick(name, |tick| {
		tick.last_started_at = Some(chrono::Utc::now());
		tick.last_error = None;
	});
}

fn note_tick_finished(name: &'static str, error: Option<&str>) {
	update_tick(name, |tick| {
		tick.last_finished_at = Some(chrono::Utc::now());
		tick.last_error = error.map(str::to_string);
	});
}

// --- Manual triggers ---

/// One wake handle per spawned job, in spawn order. In memory only: before
/// `spawn` has run there is nothing to wake, so a trigger names an unknown
/// job and fails.
static WAKERS: Mutex<Vec<(&'static str, Arc<Notify>)>> = Mutex::new(Vec::new());

/// Wakes one job's loop so its next pass starts now. When a pass is already
/// running, the wake is queued and fires right after it — the loop stays the
/// only runner, so passes never overlap. A manual run is extra: it does not
/// move the job's periodic timeline, which keeps sleeping out its full
/// interval after the pass.
pub fn trigger(name: &str) -> Result<()> {
	let wakers = WAKERS.lock().map_err(|_| Error::LockPoisoned)?;
	let Some((_, notify)) = wakers.iter().find(|(job_name, _)| *job_name == name) else {
		return Err(Error::NotFound(format!("unknown task '{name}'")));
	};
	notify.notify_one();
	Ok(())
}

// --- Run log ---

/// Records a successful run for one account. Best-effort by design: the
/// caller's work already happened, so a failed write is logged, not
/// returned.
pub fn record_success(db: &Database, task: TaskName, user_id: UserId, detail: TaskDetail) {
	insert_run(db, task, user_id, detail, None);
}

/// Records a failed run. `label` is an `Error::label`-style machine word or
/// a fixed phrase — never the error's inner text.
pub fn record_failure(
	db: &Database,
	task: TaskName,
	user_id: UserId,
	detail: TaskDetail,
	label: &str,
) {
	insert_run(db, task, user_id, detail, Some(label));
}

fn insert_run(
	db: &Database,
	task: TaskName,
	user_id: UserId,
	detail: TaskDetail,
	error: Option<&str>,
) {
	let result = db.execute(
		schemas::TASK_RUNS_INSERT,
		vec![
			DbValue::Text(task.as_str().to_string()),
			DbValue::Text(user_id.to_string()),
			DbValue::Text(chrono::Utc::now().to_rfc3339()),
			DbValue::Text(detail.to_string()),
			DbValue::from_option_text(
				error.map(|label| label.chars().take(TASK_ERROR_MAX_CHARS).collect()),
			),
		],
	);
	if let Err(e) = result {
		tracing::warn!(
			"task run log (task '{}', user {}): {}",
			task.as_str(),
			redacted_email(db, user_id),
			e.label()
		);
	}
}

/// Most runs the admin list ever returns, whatever the caller asks for.
pub const RECENT_RUNS_MAX: i64 = 200;

/// Admin: every job's last tick plus the newest runs.
pub fn admin_runs(db: &Database) -> Result<AdminTaskRuns> {
	Ok(AdminTaskRuns {
		ticks: tick_statuses(),
		runs: recent_runs(db, RECENT_RUNS_MAX)?,
	})
}

/// The newest runs, newest first, capped at [`RECENT_RUNS_MAX`].
pub fn recent_runs(db: &Database, limit: i64) -> Result<Vec<TaskRun>> {
	db.get_records(
		schemas::TASK_RUNS_RECENT,
		vec![DbValue::Integer(limit.clamp(1, RECENT_RUNS_MAX))],
	)
}

/// One periodic job: a name for the logs, its interval, and the async entry
/// point that runs one pass.
type JobFuture = Pin<Box<dyn Future<Output = Result<()>> + Send>>;

/// Why a pass runs: the loop's own schedule, or an admin trigger that woke
/// it. A triggered pass may skip gates a scheduled one respects (memory
/// extraction's due cadence); the closure decides what the difference means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
	Scheduled,
	Triggered,
}

struct BackgroundJob {
	name: &'static str,
	interval: Duration,
	run: Arc<dyn Fn(JobContext, Wake) -> JobFuture + Send + Sync>,
}

/// Everything the jobs share. Cloned into each spawned worker.
#[derive(Clone)]
pub struct JobContext {
	pub db: Arc<Database>,
	pub cache: Arc<CacheRepository>,
	pub data_dir: Arc<DataDir>,
	pub local_models_url: Option<LocalModelsUrl>,
	/// Boot-time storage limits from env config, for background writers that
	/// enforce the account quota.
	pub limits: Arc<StorageLimits>,
	/// Live reply runs: purge cancels active work before workspace removal
	/// and the sweep job drops expired completed hubs.
	pub streams: Arc<StreamRegistry>,
}

/// The registered jobs. A new periodic job is one more entry here plus its
/// module's constants — nothing else changes.
fn jobs() -> Vec<BackgroundJob> {
	vec![
		BackgroundJob {
			name: "compaction",
			interval: Duration::from_secs(COMPACTION_TASK_INTERVAL_SECS),
			run: Arc::new(|ctx, _wake| {
				Box::pin(async move {
					tick(CompactionContext {
						db: ctx.db.clone(),
						local_models_url: ctx.local_models_url.clone(),
					})
					.await
				})
			}),
		},
		BackgroundJob {
			name: "memory_extraction",
			interval: Duration::from_secs(MEMORY_TASK_INTERVAL_SECS),
			run: Arc::new(|ctx, wake| {
				Box::pin(async move {
					memory_tick(
						MemoryContext {
							db: ctx.db.clone(),
							data_dir: ctx.data_dir.clone(),
							local_models_url: ctx.local_models_url.clone(),
							limits: Arc::clone(&ctx.limits),
						},
						wake,
					)
					.await
				})
			}),
		},
		BackgroundJob {
			name: "purge",
			interval: Duration::from_secs(PURGE_TASK_INTERVAL_SECS),
			run: Arc::new(|ctx, _wake| {
				Box::pin(async move {
					purge_tick(PurgeContext {
						db: ctx.db.clone(),
						data_dir: ctx.data_dir.clone(),
						limits: Arc::clone(&ctx.limits),
						streams: ctx.streams.clone(),
					})
					.await
				})
			}),
		},
		BackgroundJob {
			name: "stream_sweep",
			interval: Duration::from_secs(STREAM_SWEEP_INTERVAL_SECS),
			run: Arc::new(|ctx, _wake| {
				Box::pin(async move {
					ctx.streams.sweep();
					Ok(())
				})
			}),
		},
	]
}

/// Spawns every registered job off the startup stack. Called once, from
/// `HandleServer::run`, before the server starts accepting requests.
pub fn spawn(ctx: JobContext) {
	for job in jobs() {
		let ctx = ctx.clone();
		let notify = Arc::new(Notify::new());
		if let Ok(mut wakers) = WAKERS.lock() {
			wakers.push((job.name, notify.clone()));
		}

		tokio::spawn(async move {
			tracing::info!("background task '{}' started", job.name);

			// The wake future lives across iterations and is recreated only
			// when consumed: a permit that lands while a pass runs or exactly
			// as the interval expires is queued, never dropped.
			let mut wake = std::pin::pin!(notify.notified());
			loop {
				let reason = tokio::select! {
					_ = sleep(job.interval) => Wake::Scheduled,
					_ = wake.as_mut() => {
						Pin::set(&mut wake, notify.notified());
						Wake::Triggered
					},
				};
				note_tick_started(job.name);
				let result = (job.run)(ctx.clone(), reason).await;
				note_tick_finished(job.name, result.as_ref().err().map(|e| e.reason_or_label()));
				if let Err(e) = result {
					tracing::warn!(
						"background task '{}' failed: {}",
						job.name,
						e.reason_or_label()
					);
				}
			}
		});
	}
}

#[cfg(test)]
#[path = "tasks.test.rs"]
mod tests;
