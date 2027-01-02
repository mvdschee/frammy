use super::conversations::{ReplyError, ReplyEvent};
use crate::{
	Error, Result,
	core::models::{auth::UserId, chat::conversations::ConversationId},
	services::providers::ProviderEvent,
};
use futures_util::{Stream, StreamExt, stream};
use std::{
	collections::{HashMap, VecDeque},
	sync::{
		Arc, Mutex, MutexGuard, PoisonError, Weak,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
	time::{Duration, Instant},
};
use tokio::sync::{
	Mutex as TokioMutex, OwnedMutexGuard, broadcast,
	watch::{self, Sender as WatchSender},
};

/// Buffered events per run, so a reconnecting client can replay everything
/// past its last seen sequence number. Deltas are tiny; this is a few MB at
/// worst.
const BUFFER_MAX_EVENTS: usize = 4000;

/// Byte budget for one run's replay buffer. A slow or reconnectable run with
/// large tool-call payloads is trimmed by bytes too, not only event count.
const BUFFER_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Broadcast queue per subscriber. A subscriber that cannot keep up lags and
/// gets a `reset` (it falls back to the persisted history), never blocking
/// the run.
const BROADCAST_CAPACITY: usize = 256;

/// Completed runs stay replayable this long, then the next registry access
/// drops them — a reconnect within the window gets the run's tail plus its
/// terminal event, later ones read as "no active stream".
const COMPLETED_RETENTION: Duration = Duration::from_secs(5 * 60);

/// Aggregate replay-buffer budget across all runs. Once exceeded, completed
/// runs are dropped oldest-first; active runs stay (each is bounded by its
/// own buffer limits).
const COMPLETED_TOTAL_MAX_BYTES: usize = 64 * 1024 * 1024;

/// Default ceilings for concurrent active reply runs and live subscribers.
const ACTIVE_RUNS_TOTAL: usize = 16;
const ACTIVE_RUNS_PER_USER: usize = 4;
const SUBSCRIBERS_PER_CONVERSATION: usize = 8;
const SUBSCRIBERS_PER_USER: usize = 16;
const SUBSCRIBERS_TOTAL: usize = 64;

/// Configurable ceilings for active reply runs and live SSE subscribers; the
/// defaults are the process-wide budgets.
#[derive(Clone, Copy)]
pub struct StreamLimits {
	pub active_runs_total: usize,
	pub active_runs_per_user: usize,
	pub subscribers_per_conversation: usize,
	pub subscribers_per_user: usize,
	pub subscribers_total: usize,
}

impl Default for StreamLimits {
	fn default() -> Self {
		Self {
			active_runs_total: ACTIVE_RUNS_TOTAL,
			active_runs_per_user: ACTIVE_RUNS_PER_USER,
			subscribers_per_conversation: SUBSCRIBERS_PER_CONVERSATION,
			subscribers_per_user: SUBSCRIBERS_PER_USER,
			subscribers_total: SUBSCRIBERS_TOTAL,
		}
	}
}

/// How often the background sweep drops expired completed hubs.
pub const STREAM_SWEEP_INTERVAL_SECS: u64 = 60;

/// Upper bound on waiting for a cancelled run to wind down before the
/// caller (stop/delete/purge) moves on.
pub const STREAM_CANCEL_WAIT: Duration = Duration::from_secs(5);

/// How many tasks must call [`HubStream::finish_one`] before the run counts
/// as completed: the reply loop, plus the title generation when one was
/// spawned. Completion only once both are done keeps the stream open until
/// the title event has passed, like the single-channel design did.
pub(crate) const REPLY_LOOP_FINISHERS: usize = 1;
pub(crate) const REPLY_LOOP_AND_TITLE_FINISHERS: usize = 2;

/// Live reply runs by conversation. Each run survives its client's
/// disconnect: the reply loop keeps emitting into the hub, and any client
/// re-attaches with the last seen sequence number (`GET
/// /conversations/{id}/stream?after=seq`).
pub struct StreamRegistry {
	limits: StreamLimits,
	subscribers: Arc<SubscriberTracker>,
	runs: Mutex<HashMap<ConversationId, Arc<HubStream>>>,
	/// Per-conversation serialization for send/delete/stop/purge. Weak
	/// entries disappear when no guard is held or awaited, so the map does
	/// not grow with conversations that finished long ago.
	conversation_locks: Mutex<HashMap<ConversationId, Weak<TokioMutex<()>>>>,
}

impl Default for StreamRegistry {
	fn default() -> Self {
		Self::new(StreamLimits::default())
	}
}

impl StreamRegistry {
	pub fn new(limits: StreamLimits) -> Self {
		Self {
			limits,
			subscribers: Arc::new(SubscriberTracker::new(limits)),
			runs: Mutex::new(HashMap::new()),
			conversation_locks: Mutex::new(HashMap::new()),
		}
	}

	/// Serializes lifecycle operations on one conversation: send setup,
	/// delete, stop, restore, and purge. The lock is held only around setup
	/// and coordination, never for the reply stream's whole lifetime.
	pub async fn lock_conversation(&self, conversation_id: ConversationId) -> OwnedMutexGuard<()> {
		let lock = {
			let mut locks = lock_recovered(&self.conversation_locks);
			match locks.get(&conversation_id).and_then(Weak::upgrade) {
				Some(existing) => existing,
				None => {
					locks.retain(|_, weak| weak.upgrade().is_some());
					let lock = Arc::new(TokioMutex::new(()));
					locks.insert(conversation_id, Arc::downgrade(&lock));
					lock
				},
			}
		};
		lock.lock_owned().await
	}

	/// Starts a fresh run for the conversation. An active (not yet completed)
	/// run refuses a second start with a conflict instead of silently
	/// replacing it and creating two writers; a completed run awaiting its
	/// reconnect window is replaced. `finishers` is how many tasks report
	/// completion (reply loop plus optional title generation).
	pub fn start(
		&self,
		conversation_id: ConversationId,
		user_id: UserId,
		finishers: usize,
	) -> Result<Arc<HubStream>> {
		let mut runs = lock_recovered(&self.runs);
		Self::sweep_locked(&mut runs);
		Self::check_start(&runs, self.limits, conversation_id, user_id)?;
		let hub = Arc::new(HubStream::new(user_id, finishers));
		runs.insert(conversation_id, Arc::clone(&hub));
		Ok(hub)
	}

	/// Preflight for `send_message` before it persists the user message: the
	/// same checks `start` applies, without inserting a run.
	pub fn ensure_startable(&self, conversation_id: ConversationId, user_id: UserId) -> Result<()> {
		let mut runs = lock_recovered(&self.runs);
		Self::sweep_locked(&mut runs);
		Self::check_start(&runs, self.limits, conversation_id, user_id)
	}

	fn check_start(
		runs: &HashMap<ConversationId, Arc<HubStream>>,
		limits: StreamLimits,
		conversation_id: ConversationId,
		user_id: UserId,
	) -> Result<()> {
		if runs.get(&conversation_id).is_some_and(|hub| !hub.is_completed()) {
			return Err(Error::Conflict(
				"a reply is already running for this conversation".to_string(),
			));
		}
		let active_total = runs.values().filter(|hub| !hub.is_completed()).count();
		if active_total >= limits.active_runs_total {
			return Err(Error::RateLimited);
		}
		let active_for_user =
			runs.values().filter(|hub| !hub.is_completed() && hub.user_id == user_id).count();
		if active_for_user >= limits.active_runs_per_user {
			return Err(Error::RateLimited);
		}
		Ok(())
	}

	/// Registers a live subscriber to `hub` for `conversation_id`. The
	/// subscriber slot is released when the returned stream drops.
	pub fn subscribe(
		&self,
		conversation_id: ConversationId,
		hub: &Arc<HubStream>,
		after: Option<u64>,
	) -> Result<impl Stream<Item = (u64, Arc<ReplyEvent>)> + Send + 'static> {
		let permit = self.subscribers.try_acquire(conversation_id, hub.user_id)?;
		Ok(hub.stream_from(after).map(move |item| {
			let _hold = &permit;
			item
		}))
	}

	/// Whether the conversation has a run that has not completed yet.
	pub fn has_active(&self, conversation_id: ConversationId) -> bool {
		let runs = lock_recovered(&self.runs);
		runs.get(&conversation_id).is_some_and(|hub| !hub.is_completed())
	}

	/// The conversation's current run for its owner, if one is still
	/// replayable. A run owned by another user is never exposed.
	pub fn get(&self, conversation_id: ConversationId, user_id: UserId) -> Option<Arc<HubStream>> {
		let mut runs = lock_recovered(&self.runs);
		Self::sweep_locked(&mut runs);
		runs.get(&conversation_id).filter(|hub| hub.user_id == user_id).cloned()
	}

	/// Cancels the owner's active run for the conversation and waits up to
	/// `wait` for its tasks to finish. Returns `true` when nothing is active
	/// any more (including when no run exists).
	pub async fn cancel_and_wait(
		&self,
		conversation_id: ConversationId,
		user_id: UserId,
		wait: Duration,
	) -> bool {
		let Some(hub) = self.get(conversation_id, user_id) else {
			return true;
		};
		hub.cancel();
		hub.wait_completed(wait).await
	}

	/// Cancels every active run owned by `user_id` and waits up to `wait` for
	/// them to finish. Returns `true` when none remain active.
	pub async fn cancel_user_runs_and_wait(&self, user_id: UserId, wait: Duration) -> bool {
		let hubs: Vec<Arc<HubStream>> = {
			let mut runs = lock_recovered(&self.runs);
			Self::sweep_locked(&mut runs);
			runs.values()
				.filter(|hub| hub.user_id == user_id && !hub.is_completed())
				.cloned()
				.collect()
		};
		for hub in &hubs {
			hub.cancel();
		}
		let deadline = Instant::now() + wait;
		for hub in &hubs {
			if !hub.wait_completed(deadline.saturating_duration_since(Instant::now())).await {
				return false;
			}
		}
		true
	}

	/// Drops completed runs past their retention window and trims completed
	/// runs oldest-first when their aggregate buffers exceed the byte budget.
	/// Safe to call from the periodic background job.
	pub fn sweep(&self) {
		let mut runs = lock_recovered(&self.runs);
		Self::sweep_locked(&mut runs);
	}

	fn sweep_locked(runs: &mut HashMap<ConversationId, Arc<HubStream>>) {
		Self::sweep_with(runs, COMPLETED_RETENTION, COMPLETED_TOTAL_MAX_BYTES);
	}

	fn sweep_with(
		runs: &mut HashMap<ConversationId, Arc<HubStream>>,
		retention: Duration,
		max_bytes: usize,
	) {
		runs.retain(|_, hub| !(hub.is_completed() && hub.age_since_completed() >= retention));
		let mut total = runs.values().map(|hub| hub.buffered_bytes()).sum::<usize>();
		if total <= max_bytes {
			return;
		}
		let mut completed: Vec<(Duration, ConversationId)> = runs
			.iter()
			.filter(|(_, hub)| hub.is_completed())
			.map(|(id, hub)| (hub.age_since_completed(), *id))
			.collect();
		completed.sort_by_key(|entry| std::cmp::Reverse(entry.0));
		for (_, id) in completed {
			if total <= max_bytes {
				break;
			}
			if let Some(hub) = runs.remove(&id) {
				total = total.saturating_sub(hub.buffered_bytes());
			}
		}
	}
}

/// Trims a replay buffer to both budgets, oldest first. The newest event is
/// kept even if it alone exceeds the byte budget so a reconnect can still
/// receive the run's terminal event; a resume point behind the trimmed head
/// becomes a `reset` in `stream_from`.
fn trim_buffer(buffer: &mut BufferState, max_events: usize, max_bytes: usize) {
	while buffer.events.len() > max_events || (buffer.bytes > max_bytes && buffer.events.len() > 1)
	{
		let Some((_, removed)) = buffer.events.pop_front() else {
			break;
		};
		buffer.bytes = buffer.bytes.saturating_sub(event_bytes(&removed));
	}
}

/// Locks with poison recovery instead of panicking: a poisoned mutex only
/// means a task panicked while holding the lock, not that the data itself is
/// inconsistent. Every critical section in this module is panic-free
/// bookkeeping (map insert/retain, deque push/pop, a counter decrement), so
/// the guarded data is still sound to use — and a hub's worst case, a
/// duplicated or dropped event, is handled downstream by the sequence-number
/// dedupe and the `reset` path.
fn lock_recovered<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct BufferState {
	events: VecDeque<(u64, Arc<ReplyEvent>)>,
	/// Approximate serialized bytes held in `events`.
	bytes: usize,
}

/// Estimate of one event's buffered payload bytes. Exact serialization would
/// cost more CPU than the bound is worth; every field that can grow is
/// counted (text, reasoning, tool metadata, assembled call arguments).
fn event_bytes(event: &ReplyEvent) -> usize {
	match event {
		ReplyEvent::Provider(ProviderEvent::Delta(text))
		| ReplyEvent::Provider(ProviderEvent::ReasoningDelta(text)) => text.len(),
		ReplyEvent::Provider(ProviderEvent::ToolDelta(delta)) => {
			delta.id.as_ref().map_or(0, String::len).saturating_add(delta.name.len())
		},
		ReplyEvent::Provider(ProviderEvent::Done {
			tool_calls,
			..
		}) => tool_calls.iter().fold(0usize, |total, call| {
			total
				.saturating_add(call.id.len())
				.saturating_add(call.name.len())
				.saturating_add(call.arguments_json.len())
		}),
		ReplyEvent::Provider(ProviderEvent::Error(error)) => error.code().len(),
		ReplyEvent::Failed(ReplyError::Provider(error)) => error.code().len(),
		ReplyEvent::Failed(error) => error.message().len(),
		ReplyEvent::ToolDone {
			id,
			name,
		} => id.len().saturating_add(name.len()),
		ReplyEvent::Title(title) => title.len(),
		ReplyEvent::Reset => 0,
	}
}

struct SubscriberCounts {
	total: usize,
	per_user: HashMap<UserId, usize>,
	per_conversation: HashMap<ConversationId, usize>,
}

struct SubscriberTracker {
	limits: StreamLimits,
	counts: Mutex<SubscriberCounts>,
}

impl SubscriberTracker {
	fn new(limits: StreamLimits) -> Self {
		Self {
			limits,
			counts: Mutex::new(SubscriberCounts {
				total: 0,
				per_user: HashMap::new(),
				per_conversation: HashMap::new(),
			}),
		}
	}

	fn try_acquire(
		self: &Arc<Self>,
		conversation_id: ConversationId,
		user_id: UserId,
	) -> Result<SubscriberPermit> {
		let mut counts = lock_recovered(&self.counts);
		let user_count = counts.per_user.get(&user_id).copied().unwrap_or(0);
		let conversation_count =
			counts.per_conversation.get(&conversation_id).copied().unwrap_or(0);
		if counts.total >= self.limits.subscribers_total
			|| user_count >= self.limits.subscribers_per_user
			|| conversation_count >= self.limits.subscribers_per_conversation
		{
			return Err(Error::RateLimited);
		}
		counts.total += 1;
		*counts.per_user.entry(user_id).or_insert(0) += 1;
		*counts.per_conversation.entry(conversation_id).or_insert(0) += 1;
		Ok(SubscriberPermit {
			tracker: Arc::clone(self),
			conversation_id,
			user_id,
		})
	}
}

/// Releases a subscriber slot when its stream drops.
struct SubscriberPermit {
	tracker: Arc<SubscriberTracker>,
	conversation_id: ConversationId,
	user_id: UserId,
}

impl Drop for SubscriberPermit {
	fn drop(&mut self) {
		let mut counts = lock_recovered(&self.tracker.counts);
		counts.total = counts.total.saturating_sub(1);
		if let Some(remaining) = counts.per_user.get_mut(&self.user_id) {
			*remaining = remaining.saturating_sub(1);
			if *remaining == 0 {
				counts.per_user.remove(&self.user_id);
			}
		}
		if let Some(remaining) = counts.per_conversation.get_mut(&self.conversation_id) {
			*remaining = remaining.saturating_sub(1);
			if *remaining == 0 {
				counts.per_conversation.remove(&self.conversation_id);
			}
		}
	}
}

/// One reply run: a sequence-numbered, replayable event buffer. Event
/// sequence numbers start at 1; the SSE wire carries them as `id:` lines so
/// a client can resume with `?after=`.
pub struct HubStream {
	/// Set by `start`; stream attach requests must come from this user.
	pub user_id: UserId,
	/// Next sequence number minus one: how many events the run emitted.
	max_seq: AtomicU64,
	buffer: Mutex<BufferState>,
	sender: broadcast::Sender<(u64, Arc<ReplyEvent>)>,
	/// Tasks still to report completion before the run counts as done.
	pending_finishers: Mutex<usize>,
	completed: AtomicBool,
	cancelled: AtomicBool,
	completed_at: Mutex<Option<Instant>>,
	completed_tx: WatchSender<bool>,
}

impl HubStream {
	fn new(user_id: UserId, finishers: usize) -> Self {
		let (sender, _) = broadcast::channel(BROADCAST_CAPACITY);
		let (completed_tx, _) = watch::channel(false);
		Self {
			user_id,
			max_seq: AtomicU64::new(0),
			buffer: Mutex::new(BufferState::default()),
			sender,
			pending_finishers: Mutex::new(finishers),
			completed: AtomicBool::new(false),
			cancelled: AtomicBool::new(false),
			completed_at: Mutex::new(None),
			completed_tx,
		}
	}

	/// Assigns the next sequence number, buffers and broadcasts the event.
	/// Never waits on subscribers: the buffer is the durable record, slow
	/// readers lag (and get a `reset`).
	pub fn emit(&self, event: ReplyEvent) -> u64 {
		let seq = self.max_seq.fetch_add(1, Ordering::Relaxed) + 1;
		let event = Arc::new(event);
		let bytes = event_bytes(&event);
		{
			let mut buffer = lock_recovered(&self.buffer);
			buffer.events.push_back((seq, Arc::clone(&event)));
			buffer.bytes = buffer.bytes.saturating_add(bytes);
			trim_buffer(&mut buffer, BUFFER_MAX_EVENTS, BUFFER_MAX_BYTES);
		}
		// No subscribers (or a full queue) is fine: everyone replays from
		// the buffer on attach.
		let _ = self.sender.send((seq, event));
		seq
	}

	/// One contributing task is done. The run completes when all are.
	pub fn finish_one(&self) {
		let mut pending = lock_recovered(&self.pending_finishers);
		*pending = pending.saturating_sub(1);
		if *pending == 0 {
			self.completed.store(true, Ordering::Release);
			*lock_recovered(&self.completed_at) = Some(Instant::now());
			let _ = self.completed_tx.send(true);
		}
	}

	/// Waits up to `timeout` for every contributing task to finish. Returns
	/// `true` once the run is completed (including when it already was).
	pub async fn wait_completed(&self, timeout: Duration) -> bool {
		if self.is_completed() {
			return true;
		}
		let mut rx = self.completed_tx.subscribe();
		if *rx.borrow_and_update() {
			return true;
		}
		match tokio::time::timeout(timeout, rx.wait_for(|done| *done)).await {
			Ok(Ok(_)) => true,
			_ => self.is_completed(),
		}
	}

	/// Approximate serialized bytes currently held by the replay buffer.
	pub fn buffered_bytes(&self) -> usize {
		lock_recovered(&self.buffer).bytes
	}

	/// Requests generation stop; the reply loop persists what it has and
	/// ends the run at the next check.
	pub fn cancel(&self) {
		self.cancelled.store(true, Ordering::Release);
	}

	pub fn is_cancelled(&self) -> bool {
		self.cancelled.load(Ordering::Acquire)
	}

	pub fn is_completed(&self) -> bool {
		self.completed.load(Ordering::Acquire)
	}

	fn age_since_completed(&self) -> Duration {
		lock_recovered(&self.completed_at).map(|at| at.elapsed()).unwrap_or_default()
	}

	/// Everything past `after` (the whole run when `after` is `None`), then
	/// the live tail. The broadcast subscription happens before the buffer
	/// is read, so nothing in between is missed; duplicates are dropped by
	/// sequence number.
	///
	/// Ends after the run completed and its last event passed. When a
	/// subscriber falls too far behind (`Lagged`) or its resume point is no
	/// longer buffered, the stream yields a single [`ReplyEvent::Reset`] and
	/// ends: the client falls back to the persisted history.
	pub fn stream_from(
		self: &Arc<Self>,
		after: Option<u64>,
	) -> impl Stream<Item = (u64, Arc<ReplyEvent>)> + Send + 'static {
		let mut rx = self.sender.subscribe();
		let replay: Vec<(u64, Arc<ReplyEvent>)> = {
			let buffer = lock_recovered(&self.buffer);
			// A resume point older than the buffer's head is a gap the
			// client cannot paper over: reset instead of replaying holes.
			if let (Some(after), Some((first, _))) = (after, buffer.events.front())
				&& after.checked_add(1).is_none_or(|next| next < *first)
			{
				return stream::once(async move { (0, Arc::new(ReplyEvent::Reset)) }).boxed();
			}
			buffer
				.events
				.iter()
				.filter(move |(seq, _)| after.is_none_or(|after| *seq > after))
				.cloned()
				.collect()
		};
		let state = FollowState {
			hub: Arc::clone(self),
			rx,
			replay: replay.into_iter(),
			last: after.unwrap_or(0),
			done: false,
		};
		stream::unfold(state, |mut st| async move {
			loop {
				if st.done {
					return None;
				}
				// Replay first; the live receiver covers everything since.
				if let Some((seq, event)) = st.replay.next() {
					if seq <= st.last {
						continue;
					}
					st.last = seq;
					return Some(((seq, event), st));
				}
				// Completed and nothing left: the run is over.
				if st.hub.is_completed() && st.last >= st.hub.max_seq.load(Ordering::Acquire) {
					return None;
				}
				match st.rx.recv().await {
					Ok((seq, event)) => {
						if seq <= st.last {
							continue;
						}
						st.last = seq;
						return Some(((seq, event), st));
					},
					Err(broadcast::error::RecvError::Lagged(_)) => {
						st.done = true;
						return Some(((0, Arc::new(ReplyEvent::Reset)), st));
					},
					Err(broadcast::error::RecvError::Closed) => return None,
				}
			}
		})
		.boxed()
	}
}

/// Unfold state for [`HubStream::stream_from`].
struct FollowState {
	hub: Arc<HubStream>,
	rx: broadcast::Receiver<(u64, Arc<ReplyEvent>)>,
	replay: std::vec::IntoIter<(u64, Arc<ReplyEvent>)>,
	/// Highest sequence number handed out so far; also the resume floor.
	last: u64,
	done: bool,
}

#[cfg(test)]
#[path = "stream_hub.test.rs"]
mod tests;
