use super::conversations::{ReplyError, ReplyEvent};
use crate::{
	core::models::{auth::UserId, chat::conversations::ConversationId},
	services::providers::ProviderEvent,
};
use futures_util::{Stream, StreamExt, stream};
use std::{
	collections::{HashMap, VecDeque},
	sync::{
		Arc, Mutex, MutexGuard, PoisonError,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
	time::{Duration, Instant},
};
use tokio::sync::broadcast;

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
#[derive(Default)]
pub struct StreamRegistry {
	runs: Mutex<HashMap<ConversationId, Arc<HubStream>>>,
}

impl StreamRegistry {
	/// Starts a fresh run for the conversation, replacing any previous one.
	/// `finishers` is how many tasks will report completion (reply loop plus
	/// optional title generation).
	pub fn start(
		&self,
		conversation_id: ConversationId,
		user_id: UserId,
		finishers: usize,
	) -> Arc<HubStream> {
		let mut runs = lock_recovered(&self.runs);
		Self::sweep(&mut runs);
		let hub = Arc::new(HubStream::new(user_id, finishers));
		runs.insert(conversation_id, Arc::clone(&hub));
		hub
	}

	/// The conversation's current run, if one is still replayable.
	pub fn get(&self, conversation_id: ConversationId) -> Option<Arc<HubStream>> {
		let mut runs = lock_recovered(&self.runs);
		Self::sweep(&mut runs);
		runs.get(&conversation_id).cloned()
	}

	/// Drops completed runs past their retention window. Runs on every
	/// access, so there is no janitor task.
	fn sweep(runs: &mut HashMap<ConversationId, Arc<HubStream>>) {
		runs.retain(|_, hub| {
			!(hub.is_completed() && hub.age_since_completed() >= COMPLETED_RETENTION)
		});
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
		ReplyEvent::Title(title) => title.len(),
		ReplyEvent::Reset => 0,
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
}

impl HubStream {
	fn new(user_id: UserId, finishers: usize) -> Self {
		let (sender, _) = broadcast::channel(BROADCAST_CAPACITY);
		Self {
			user_id,
			max_seq: AtomicU64::new(0),
			buffer: Mutex::new(BufferState::default()),
			sender,
			pending_finishers: Mutex::new(finishers),
			completed: AtomicBool::new(false),
			cancelled: AtomicBool::new(false),
			completed_at: Mutex::new(None),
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
		}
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
				&& after + 1 < *first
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
