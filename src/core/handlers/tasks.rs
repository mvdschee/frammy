//! Background tasks: the long-running periodic jobs spawned once at startup.
//! One tokio task per job, each with its own interval; a job's failure is
//! logged and the loop continues — a bad tick never stops the worker.

use crate::{
	Result,
	core::{
		handlers::{
			chat::{
				compaction::{COMPACTION_TASK_INTERVAL_SECS, CompactionContext, tick},
				stream_hub::{STREAM_SWEEP_INTERVAL_SECS, StreamRegistry},
			},
			memory::memory_extract::{
				MEMORY_TASK_INTERVAL_SECS, MemoryContext, tick as memory_tick,
			},
			purge::{PURGE_TASK_INTERVAL_SECS, PurgeContext, tick as purge_tick},
		},
		models::config::{DataDir, LocalModelsUrl},
	},
	repository::{cache::CacheRepository, db::Database},
};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::time::sleep;

/// One periodic job: a name for the logs, its interval, and the async entry
/// point that runs one pass.
type JobFuture = Pin<Box<dyn Future<Output = Result<()>> + Send>>;

struct BackgroundJob {
	name: &'static str,
	interval: Duration,
	run: Arc<dyn Fn(JobContext) -> JobFuture + Send + Sync>,
}

/// Everything the jobs share. Cloned into each spawned worker.
#[derive(Clone)]
pub struct JobContext {
	pub db: Arc<Database>,
	pub cache: Arc<CacheRepository>,
	pub data_dir: Arc<DataDir>,
	pub local_models_url: Option<LocalModelsUrl>,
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
			run: Arc::new(|ctx| {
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
			run: Arc::new(|ctx| {
				Box::pin(async move {
					memory_tick(MemoryContext {
						db: ctx.db.clone(),
						data_dir: ctx.data_dir.clone(),
						local_models_url: ctx.local_models_url.clone(),
					})
					.await
				})
			}),
		},
		BackgroundJob {
			name: "purge",
			interval: Duration::from_secs(PURGE_TASK_INTERVAL_SECS),
			run: Arc::new(|ctx| {
				Box::pin(async move {
					purge_tick(PurgeContext {
						db: ctx.db.clone(),
						data_dir: ctx.data_dir.clone(),
						streams: ctx.streams.clone(),
					})
					.await
				})
			}),
		},
		BackgroundJob {
			name: "stream_sweep",
			interval: Duration::from_secs(STREAM_SWEEP_INTERVAL_SECS),
			run: Arc::new(|ctx| {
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

		tokio::spawn(async move {
			tracing::info!("background task '{}' started", job.name);

			loop {
				sleep(job.interval).await;
				if let Err(e) = (job.run)(ctx.clone()).await {
					tracing::warn!("background task '{}' failed: {}", job.name, e.label());
				}
			}
		});
	}
}
