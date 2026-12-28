use super::{AsyncGate, BlockingGate};
use std::{
	sync::{Arc, mpsc},
	thread,
	time::Duration,
};

#[tokio::test]
async fn async_gate_holds_the_cap_until_a_permit_drops() {
	let gate = Arc::new(AsyncGate::new(1));
	let first = gate.acquire().await.expect("first permit");
	let (tx, mut rx) = tokio::sync::mpsc::channel(1);
	let waiter = {
		let gate = Arc::clone(&gate);
		tokio::spawn(async move {
			let _second = gate.acquire().await.expect("second permit");
			let _ = tx.send(()).await;
		})
	};
	assert!(tokio::time::timeout(Duration::from_millis(50), rx.recv()).await.is_err());

	drop(first);
	assert!(
		tokio::time::timeout(Duration::from_secs(1), rx.recv())
			.await
			.expect("waiter wakes")
			.is_some()
	);
	waiter.await.expect("waiter task");
	// The waiter dropped its permit; the gate is free again.
	let _again = gate.acquire().await.expect("permit returned");
}

#[test]
fn blocking_gate_caps_and_releases_permits() {
	let gate = BlockingGate::new(1);
	let first = gate.try_acquire().expect("first permit");
	assert!(gate.try_acquire().is_none());

	let (started_tx, started_rx) = mpsc::channel();
	let (acquired_tx, acquired_rx) = mpsc::channel();
	let waiter = {
		let gate = Arc::clone(&gate);
		thread::spawn(move || {
			started_tx.send(()).expect("signal start");
			let _permit = gate.acquire();
			acquired_tx.send(()).expect("signal acquire");
		})
	};
	started_rx.recv().expect("thread started");
	assert!(acquired_rx.recv_timeout(Duration::from_millis(50)).is_err());

	drop(first);
	acquired_rx.recv_timeout(Duration::from_secs(1)).expect("waiter acquires");
	waiter.join().expect("waiter thread");
	assert!(gate.try_acquire().is_some());
}
