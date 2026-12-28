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
