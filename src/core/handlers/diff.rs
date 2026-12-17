//! Line diff for the system-instruction gather flow.

// Line diff for the system-instruction gather flow. Hand-rolled LCS on
// lines: the instruction is a few dozen lines, so the O(n·m) table is
// trivial, and a fixed algorithm keeps the review rows deterministic —
// the same old/new pair always produces the same rows.
use serde::Serialize;

/// What happened to one line pair between the old and proposed instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffStatus {
	/// Unchanged context line.
	Same,
	/// Present in the proposal only.
	Added,
	/// Present in the old instruction only.
	Removed,
	/// An old line replaced by a different proposal line.
	Changed,
}

/// One review row: the old and new text of a line pair. `Same` rows carry
/// the line in both fields (context); a `Changed` row carries both so the
/// reviewer compares them; `Added`/`Removed` carry only one side.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiffRow {
	pub status: DiffStatus,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub old: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub new: Option<String>,
}

enum Op {
	Same(String),
	Added(String),
	Removed(String),
}

/// Diffs two texts line by line. Trailing newlines are ignored (`lines()`),
/// so an instruction ending with or without a newline reads as identical.
pub fn line_diff(old: &str, new: &str) -> Vec<DiffRow> {
	let a: Vec<&str> = old.lines().collect();
	let b: Vec<&str> = new.lines().collect();
	let n = a.len();
	let m = b.len();

	// lcs[i][j] = length of the longest common subsequence of a[i..] and b[j..].
	let mut lcs = vec![vec![0u32; m + 1]; n + 1];
	for i in (0..n).rev() {
		for j in (0..m).rev() {
			lcs[i][j] = if a[i] == b[j] {
				lcs[i + 1][j + 1] + 1
			} else {
				lcs[i + 1][j].max(lcs[i][j + 1])
			};
		}
	}

	let mut ops = Vec::new();
	let (mut i, mut j) = (0usize, 0usize);
	while i < n && j < m {
		if a[i] == b[j] {
			ops.push(Op::Same(a[i].to_string()));
			i += 1;
			j += 1;
		} else if lcs[i + 1][j] >= lcs[i][j + 1] {
			ops.push(Op::Removed(a[i].to_string()));
			i += 1;
		} else {
			ops.push(Op::Added(b[j].to_string()));
			j += 1;
		}
	}
	ops.extend(a[i..].iter().map(|line| Op::Removed(line.to_string())));
	ops.extend(b[j..].iter().map(|line| Op::Added(line.to_string())));

	// Consecutive add/remove runs become `Changed` pairs where they overlap,
	// so the reviewer sees one accept/reject row per edited line instead of
	// two disconnected halves.
	let mut rows = Vec::new();
	let mut pending_removed: Vec<String> = Vec::new();
	let mut pending_added: Vec<String> = Vec::new();

	let flush = |rows: &mut Vec<DiffRow>,
	             pending_removed: &mut Vec<String>,
	             pending_added: &mut Vec<String>| {
		let changed = pending_removed.len().min(pending_added.len());
		for index in 0..changed {
			rows.push(DiffRow {
				status: DiffStatus::Changed,
				old: Some(pending_removed[index].clone()),
				new: Some(pending_added[index].clone()),
			});
		}
		for line in pending_removed.drain(changed..) {
			rows.push(DiffRow {
				status: DiffStatus::Removed,
				old: Some(line),
				new: None,
			});
		}
		for line in pending_added.drain(changed..) {
			rows.push(DiffRow {
				status: DiffStatus::Added,
				old: None,
				new: Some(line),
			});
		}
		pending_removed.clear();
		pending_added.clear();
	};

	for op in ops {
		match op {
			Op::Same(line) => {
				flush(&mut rows, &mut pending_removed, &mut pending_added);
				rows.push(DiffRow {
					status: DiffStatus::Same,
					old: Some(line.clone()),
					new: Some(line),
				});
			},
			Op::Removed(line) => pending_removed.push(line),
			Op::Added(line) => pending_added.push(line),
		}
	}
	flush(&mut rows, &mut pending_removed, &mut pending_added);

	rows
}

#[cfg(test)]
#[path = "diff.test.rs"]
mod tests;
