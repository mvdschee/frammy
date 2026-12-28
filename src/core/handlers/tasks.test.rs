use super::*;
use crate::{
	Error, ProviderError,
	config::{STORE_DB_FILE, STORE_KEY_FILE},
	core::models::{filesystem::SafePath, tasks::TASK_DETAIL_MAX_CHARS},
	repository::db::DbValue,
	utils::{TestDir, seed_user},
};

fn open_store(name: &str) -> Result<(Database, TestDir)> {
	let dir = TestDir::named(name)?;
	let dir_str = dir.path_str();
	let db = Database::open(
		&SafePath::new(&format!("{dir_str}/{STORE_DB_FILE}"))?,
		&SafePath::new(&format!("{dir_str}/{STORE_KEY_FILE}"))?,
	)?;
	Ok((db, dir))
}

#[test]
fn success_and_failure_round_trip_newest_first() -> Result<()> {
	let (db, _dir) = open_store("frammy-tasks-run-log")?;
	let alice = seed_user(&db, UserId::new());
	let bob = seed_user(&db, UserId::new());

	record_success(&db, TaskName::Compaction, alice, TaskDetail::new("conversation c1"));
	record_failure(&db, TaskName::Purge, bob, TaskDetail::new("conversation c2"), "conflict");

	let runs = recent_runs(&db, 10)?;
	assert_eq!(runs.len(), 2);
	assert_eq!(runs[0].task, TaskName::Purge);
	assert_eq!(runs[0].user_id, bob);
	assert_eq!(runs[0].error.as_deref(), Some("conflict"));
	assert_eq!(runs[1].task, TaskName::Compaction);
	assert_eq!(runs[1].user_id, alice);
	assert_eq!(runs[1].email.to_string(), format!("user-{alice}@example.com"));
	assert_eq!(runs[1].detail.as_ref().map(|d| d.to_string()).as_deref(), Some("conversation c1"));
	assert!(runs[1].error.is_none());
	Ok(())
}

#[test]
fn recent_runs_caps_the_limit() -> Result<()> {
	let (db, _dir) = open_store("frammy-tasks-run-cap")?;
	let user = seed_user(&db, UserId::new());
	record_success(&db, TaskName::Purge, user, TaskDetail::new("trash"));

	assert_eq!(recent_runs(&db, 0)?.len(), 1);
	assert_eq!(recent_runs(&db, 10_000)?.len(), 1);
	Ok(())
}

#[test]
fn run_rows_cascade_on_user_delete() -> Result<()> {
	let (db, _dir) = open_store("frammy-tasks-run-cascade")?;
	let user = seed_user(&db, UserId::new());
	record_success(&db, TaskName::Purge, user, TaskDetail::new("trash"));
	assert_eq!(recent_runs(&db, 10)?.len(), 1);

	db.execute("DELETE FROM users WHERE id = ?1", vec![DbValue::Text(user.to_string())])?;
	assert!(recent_runs(&db, 10)?.is_empty());
	Ok(())
}

#[test]
fn task_name_round_trips_and_rejects_unknown() {
	for name in [TaskName::Compaction, TaskName::MemoryExtraction, TaskName::Purge] {
		assert_eq!(TaskName::try_parse(name.as_str()).unwrap(), name);
	}
	assert!(TaskName::try_parse("stream_sweep").is_err());
}

#[test]
fn detail_is_capped() {
	let detail = TaskDetail::new("x".repeat(TASK_DETAIL_MAX_CHARS + 50));
	assert_eq!(detail.to_string().chars().count(), TASK_DETAIL_MAX_CHARS);
}

#[test]
fn reason_exposes_only_content_free_text() {
	assert_eq!(
		Error::Task("1 of 2 conversations failed".to_string()).reason_or_label(),
		"1 of 2 conversations failed"
	);
	assert_eq!(
		Error::Provider(ProviderError::Timeout).reason(),
		Some(ProviderError::Timeout.code())
	);
	// Arbitrary text stays behind the label.
	assert_eq!(Error::Chat("anything".to_string()).reason(), None);
	assert_eq!(Error::Chat("anything".to_string()).reason_or_label(), "chat");
}

#[test]
fn tick_status_tracks_start_finish_and_error() {
	let name = "tick_status_test_job";
	note_tick_started(name);
	note_tick_finished(name, Some("database"));

	let tick = tick_statuses().into_iter().find(|tick| tick.name == name).expect("tick recorded");
	assert!(tick.last_started_at.is_some());
	assert!(tick.last_finished_at.is_some());
	assert_eq!(tick.last_error.as_deref(), Some("database"));

	note_tick_started(name);
	assert_eq!(
		tick_statuses().into_iter().find(|tick| tick.name == name).and_then(|tick| tick.last_error),
		None,
		"a new tick clears the previous error"
	);
}
