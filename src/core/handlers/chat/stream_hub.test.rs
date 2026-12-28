use super::*;
use crate::services::providers::ProviderEvent;
use futures_util::StreamExt;

fn delta(text: &str) -> ReplyEvent {
	ReplyEvent::Provider(ProviderEvent::Delta(text.to_string()))
}

fn push(buffer: &mut BufferState, seq: u64, event: ReplyEvent) {
	let event = Arc::new(event);
	buffer.bytes = buffer.bytes.saturating_add(event_bytes(&event));
	buffer.events.push_back((seq, event));
}

#[test]
fn buffer_byte_budget_evicts_oldest_events_and_keeps_the_newest() {
	let mut buffer = BufferState::default();
	for seq in 1..=3 {
		push(&mut buffer, seq, delta(&"x".repeat(100)));
	}

	trim_buffer(&mut buffer, 10, 250);
	let seqs: Vec<u64> = buffer.events.iter().map(|(seq, _)| *seq).collect();
	assert_eq!(seqs, vec![2, 3]);
	assert_eq!(buffer.bytes, 200);

	// A single oversized event is kept rather than dropped.
	trim_buffer(&mut buffer, 10, 10);
	let seqs: Vec<u64> = buffer.events.iter().map(|(seq, _)| *seq).collect();
	assert_eq!(seqs, vec![3]);
	assert_eq!(buffer.bytes, 100);
}

#[test]
fn buffer_event_cap_still_applies() {
	let mut buffer = BufferState::default();
	for seq in 1..=5 {
		push(&mut buffer, seq, delta("a"));
	}

	trim_buffer(&mut buffer, 3, usize::MAX);
	let seqs: Vec<u64> = buffer.events.iter().map(|(seq, _)| *seq).collect();
	assert_eq!(seqs, vec![3, 4, 5]);
	assert_eq!(buffer.bytes, 3);
}

#[tokio::test]
async fn evicted_events_reset_a_reconnecting_subscriber() {
	let hub = Arc::new(HubStream::new(UserId::new(), 1));
	hub.emit(delta("first"));
	hub.emit(delta("second"));
	{
		let mut buffer = lock_recovered(&hub.buffer);
		trim_buffer(&mut buffer, BUFFER_MAX_EVENTS, 1);
	}

	let events: Vec<(u64, Arc<ReplyEvent>)> = hub.stream_from(Some(0)).take(1).collect().await;
	assert_eq!(events.len(), 1);
	assert_eq!(*events[0].1, ReplyEvent::Reset);
}

#[tokio::test]
async fn max_resume_point_resets_instead_of_overflowing() {
	let hub = Arc::new(HubStream::new(UserId::new(), 1));
	hub.emit(delta("first"));

	let events: Vec<(u64, Arc<ReplyEvent>)> =
		hub.stream_from(Some(u64::MAX)).take(1).collect().await;
	assert_eq!(events.len(), 1);
	assert_eq!(*events[0].1, ReplyEvent::Reset);
}

#[test]
fn registry_lookup_is_owner_scoped() {
	let registry = StreamRegistry::default();
	let conversation = ConversationId::new();
	let owner = UserId::new();
	let other = UserId::new();
	let hub = registry.start(conversation, owner, 1).expect("start run");

	assert!(registry.has_active(conversation));
	assert!(registry.get(conversation, owner).is_some());
	assert!(registry.get(conversation, other).is_none());
	hub.finish_one();
	assert!(!registry.has_active(conversation));
	assert!(registry.get(conversation, other).is_none());
}

#[test]
fn start_refuses_to_replace_an_active_run_but_replaces_a_completed_one() {
	let registry = StreamRegistry::default();
	let conversation = ConversationId::new();
	let user = UserId::new();
	let first = registry.start(conversation, user, 1).expect("first run");

	let second = registry.start(conversation, user, 1);
	assert!(matches!(second, Err(Error::Conflict(_))));
	assert!(Arc::ptr_eq(&first, &registry.get(conversation, user).expect("original run")));

	first.finish_one();
	let replacement = registry.start(conversation, user, 1).expect("replacement run");
	assert!(!Arc::ptr_eq(&first, &replacement));
	assert!(Arc::ptr_eq(&replacement, &registry.get(conversation, user).expect("new run")));
}

#[tokio::test]
async fn conversation_locks_serialize_access() {
	use std::sync::atomic::AtomicBool;

	let registry = Arc::new(StreamRegistry::default());
	let conversation = ConversationId::new();
	let guard = registry.lock_conversation(conversation).await;
	let entered = Arc::new(AtomicBool::new(false));
	let spawned = {
		let registry = Arc::clone(&registry);
		let entered = Arc::clone(&entered);
		tokio::spawn(async move {
			let _guard = registry.lock_conversation(conversation).await;
			entered.store(true, Ordering::SeqCst);
		})
	};
	tokio::time::sleep(Duration::from_millis(20)).await;
	assert!(!entered.load(Ordering::SeqCst));
	drop(guard);
	spawned.await.expect("lock task");
	assert!(entered.load(Ordering::SeqCst));
}

#[tokio::test]
async fn wait_completed_resolves_on_completion_and_times_out_otherwise() {
	let hub = Arc::new(HubStream::new(UserId::new(), 1));
	let waiter = Arc::clone(&hub);
	let finisher = tokio::spawn(async move {
		tokio::time::sleep(Duration::from_millis(10)).await;
		waiter.finish_one();
	});
	assert!(hub.wait_completed(Duration::from_secs(1)).await);
	finisher.await.expect("finisher task");

	let stuck = HubStream::new(UserId::new(), 2);
	assert!(!stuck.wait_completed(Duration::from_millis(10)).await);
}

#[test]
fn sweep_drops_expired_and_over_budget_completed_runs_oldest_first() {
	let mut runs = HashMap::new();
	let old_id = ConversationId::new();
	let recent_id = ConversationId::new();
	let active_id = ConversationId::new();

	let old = HubStream::new(UserId::new(), 1);
	old.emit(delta(&"x".repeat(100)));
	old.finish_one();
	*lock_recovered(&old.completed_at) = Some(Instant::now() - Duration::from_secs(600));
	runs.insert(old_id, Arc::new(old));

	let recent = HubStream::new(UserId::new(), 1);
	recent.emit(delta(&"y".repeat(100)));
	recent.finish_one();
	runs.insert(recent_id, Arc::new(recent));

	let active = HubStream::new(UserId::new(), 2);
	active.emit(delta(&"z".repeat(100)));
	runs.insert(active_id, Arc::new(active));

	// Retention drops the expired completed run; the recent completed and
	// active runs stay.
	StreamRegistry::sweep_with(&mut runs, Duration::from_secs(300), usize::MAX);
	assert!(!runs.contains_key(&old_id));
	assert!(runs.contains_key(&recent_id));
	assert!(runs.contains_key(&active_id));

	// Over the byte budget, the oldest completed run is dropped while the
	// active run is never swept.
	let older_completed = ConversationId::new();
	let older = HubStream::new(UserId::new(), 1);
	older.emit(delta(&"a".repeat(100)));
	older.finish_one();
	*lock_recovered(&older.completed_at) = Some(Instant::now() - Duration::from_secs(60));
	runs.insert(older_completed, Arc::new(older));
	StreamRegistry::sweep_with(&mut runs, Duration::from_secs(300), 200);
	assert!(!runs.contains_key(&older_completed));
	assert!(runs.contains_key(&recent_id));
	assert!(runs.contains_key(&active_id));

	// Even a budget below the active run's bytes never drops an active run;
	// every completed run is dropped first.
	StreamRegistry::sweep_with(&mut runs, Duration::from_secs(300), 50);
	assert!(runs.contains_key(&active_id));
	assert!(!runs.contains_key(&recent_id));
}

#[test]
fn active_run_budgets_cap_per_user_and_total() {
	let registry = StreamRegistry::new(StreamLimits {
		active_runs_total: 2,
		active_runs_per_user: 1,
		..StreamLimits::default()
	});
	let first_id = ConversationId::new();
	let user_a = UserId::new();
	let second_id = ConversationId::new();
	let user_b = UserId::new();
	let third_id = ConversationId::new();
	let user_c = UserId::new();

	let first = registry.start(first_id, user_a, 1).expect("first run");
	// Over the per-user cap; the refused start inserts nothing.
	assert!(matches!(registry.start(second_id, user_a, 1), Err(Error::RateLimited)));
	assert!(!registry.has_active(second_id));

	registry.start(second_id, user_b, 1).expect("second user run");
	// Over the global cap.
	assert!(matches!(registry.start(third_id, user_c, 1), Err(Error::RateLimited)));
	assert!(!registry.has_active(third_id));
	assert!(matches!(registry.ensure_startable(third_id, user_c), Err(Error::RateLimited)));

	// Finishing frees the per-user and total slots.
	first.finish_one();
	registry.ensure_startable(third_id, user_c).expect("capacity freed");
	registry.start(third_id, user_c, 1).expect("third user run");
	assert!(!registry.has_active(first_id));
	assert!(registry.has_active(second_id));
	assert!(registry.has_active(third_id));

	// The conversation conflict still comes before the budget check.
	assert!(matches!(registry.start(second_id, user_b, 1), Err(Error::Conflict(_))));
}

#[test]
fn subscriber_budgets_cap_per_conversation_and_release_on_drop() {
	let registry = StreamRegistry::new(StreamLimits {
		subscribers_per_conversation: 1,
		..StreamLimits::default()
	});
	let conversation = ConversationId::new();
	let user = UserId::new();
	let hub = registry.start(conversation, user, 1).expect("run");

	let first = registry.subscribe(conversation, &hub, None).expect("first subscriber");
	assert!(matches!(registry.subscribe(conversation, &hub, None), Err(Error::RateLimited)));
	drop(first);
	let _second = registry.subscribe(conversation, &hub, None).expect("slot released");
}

#[test]
fn subscriber_budgets_cap_per_user_and_total() {
	let registry = StreamRegistry::new(StreamLimits {
		active_runs_total: 10,
		active_runs_per_user: 10,
		subscribers_per_conversation: 10,
		subscribers_per_user: 1,
		subscribers_total: 2,
	});
	let user_a = UserId::new();
	let user_b = UserId::new();
	let user_c = UserId::new();
	let conv_a = ConversationId::new();
	let conv_a2 = ConversationId::new();
	let conv_b = ConversationId::new();
	let conv_c = ConversationId::new();
	let hub_a = registry.start(conv_a, user_a, 1).expect("a run");
	let hub_a2 = registry.start(conv_a2, user_a, 1).expect("a second run");
	let hub_b = registry.start(conv_b, user_b, 1).expect("b run");
	let hub_c = registry.start(conv_c, user_c, 1).expect("c run");

	let a_view = registry.subscribe(conv_a, &hub_a, None).expect("a subscriber");
	assert!(matches!(registry.subscribe(conv_a2, &hub_a2, None), Err(Error::RateLimited)));
	let b_view = registry.subscribe(conv_b, &hub_b, None).expect("b subscriber");
	assert!(matches!(registry.subscribe(conv_c, &hub_c, None), Err(Error::RateLimited)));
	drop(a_view);
	let c_view = registry.subscribe(conv_c, &hub_c, None).expect("slot released");
	drop((b_view, c_view));
}
