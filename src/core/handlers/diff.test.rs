use super::{DiffRow, DiffStatus, line_diff};

fn statuses(rows: &[DiffRow]) -> Vec<DiffStatus> {
	rows.iter().map(|r| r.status).collect()
}

#[test]
fn identical_text_is_all_context() {
	let rows = line_diff("alpha\nbeta\n", "alpha\nbeta");
	assert_eq!(statuses(&rows), vec![DiffStatus::Same, DiffStatus::Same]);
	assert_eq!(rows[0].old.as_deref(), Some("alpha"));
	assert_eq!(rows[0].new.as_deref(), Some("alpha"));
}

#[test]
fn empty_old_text_is_all_added() {
	let rows = line_diff("", "one\ntwo");
	assert_eq!(statuses(&rows), vec![DiffStatus::Added, DiffStatus::Added]);
	assert_eq!(rows[0].new.as_deref(), Some("one"));
	assert!(rows[0].old.is_none());
}

#[test]
fn empty_new_text_is_all_removed() {
	let rows = line_diff("one\ntwo", "");
	assert_eq!(statuses(&rows), vec![DiffStatus::Removed, DiffStatus::Removed]);
	assert_eq!(rows[0].old.as_deref(), Some("one"));
	assert!(rows[0].new.is_none());
}

#[test]
fn both_empty_has_no_rows() {
	assert!(line_diff("", "").is_empty());
}

#[test]
fn replaced_run_pairs_into_changed_rows() {
	let rows = line_diff("keep\nold one\nold two\nend", "keep\nnew one\nnew two\nend");
	assert_eq!(
		statuses(&rows),
		vec![DiffStatus::Same, DiffStatus::Changed, DiffStatus::Changed, DiffStatus::Same]
	);
	assert_eq!(rows[1].old.as_deref(), Some("old one"));
	assert_eq!(rows[1].new.as_deref(), Some("new one"));
}

#[test]
fn uneven_run_leaves_extra_side_single() {
	// one removed line, two added lines: one Changed pair + one Added
	let rows = line_diff("old", "new one\nnew two");
	assert_eq!(statuses(&rows), vec![DiffStatus::Changed, DiffStatus::Added]);
}

#[test]
fn insertion_between_contexts() {
	let rows = line_diff("a\nc", "a\nb\nc");
	assert_eq!(statuses(&rows), vec![DiffStatus::Same, DiffStatus::Added, DiffStatus::Same]);
}

#[test]
fn deletion_between_contexts() {
	let rows = line_diff("a\nb\nc", "a\nc");
	assert_eq!(statuses(&rows), vec![DiffStatus::Same, DiffStatus::Removed, DiffStatus::Same]);
}
