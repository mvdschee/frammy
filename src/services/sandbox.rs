//! The tool sandbox: every tool call that runs code (`bash`,
//! `render_preview`) executes inside bubblewrap (`bwrap`), whose mount, PID,
//! user and IPC namespaces contain only the system directories, a tmpfs and
//! the conversation's own tool roots. `store.db`, the keyfile, `memories/`
//! and other users' folders are not permission-gated in the sandbox: they
//! are not present. See `.local/sandbox-plan.md` and `SECURITY.md`.

use crate::{Error, Result};
use nix::{
	sys::signal::{Signal, killpg},
	unistd::Pid,
};
use std::{
	env,
	io::Read,
	os::unix::process::CommandExt,
	path::{Path, PathBuf},
	process::{Child, Command, Stdio},
	thread,
	time::{Duration, Instant},
};

/// Cap on stdout and stderr each, so one command cannot exhaust memory with
/// its output. Truncation is reported to the caller.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;

/// How often the runner polls the sandbox process, same as the browser spawn.
const POLL: Duration = Duration::from_millis(20);

/// `bwrap` install locations checked after `PATH`.
const BWRAP_STANDARD_PATHS: &[&str] = &["/usr/bin/bwrap", "/usr/local/bin/bwrap"];

/// The folders the sandboxed command may see, as (source, destination) pairs
/// bound read-write or read-only. The source is the folder in the running
/// container, the destination where it appears inside the sandbox; most
/// callers bind at the real path (source == destination), the bash tool maps
/// the chat's virtual mount folders at `/attachments`, `/project`,
/// `/artifact` and `/design_system`. Everything else is not hidden behind a
/// permission, it does not exist.
#[derive(Debug, Clone)]
pub struct SandboxRoots {
	pub writable: Vec<(PathBuf, PathBuf)>,
	pub readonly: Vec<(PathBuf, PathBuf)>,
}

impl SandboxRoots {
	/// Validates the roots: absolute, not the filesystem root, and no writable
	/// root that contains another root — a parent bind would expose everything
	/// below it, including sibling tool roots. A read-only root nested under a
	/// writable one is allowed only when it is also mounted read-only back over
	/// that path inside the writable destination, so the nested folder is
	/// narrowed instead of exposed writable through the parent bind.
	pub fn new(
		writable: Vec<(PathBuf, PathBuf)>,
		readonly: Vec<(PathBuf, PathBuf)>,
	) -> Result<Self> {
		for (source, destination) in writable.iter().chain(readonly.iter()) {
			validate_root(source)?;
			validate_root(destination)?;
		}
		for (index, (outer_source, outer_dest)) in writable.iter().enumerate() {
			for (other_index, (other_source, _)) in writable.iter().enumerate() {
				if index != other_index
					&& other_source != outer_source
					&& other_source.starts_with(outer_source)
				{
					return Err(Error::Chat(format!(
						"sandbox root {} is inside sandbox root {}, which would expose everything below it",
						other_source.display(),
						outer_source.display(),
					)));
				}
			}
			for (inner_source, _) in &readonly {
				if inner_source == outer_source || !inner_source.starts_with(outer_source) {
					continue;
				}
				let exposed = match inner_source.strip_prefix(outer_source) {
					Ok(relative) => outer_dest.join(relative),
					Err(_) => continue,
				};
				let narrowed = readonly
					.iter()
					.any(|(source, destination)| source == inner_source && destination == &exposed);
				if !narrowed {
					return Err(Error::Chat(format!(
						"sandbox readonly root {} is inside writable root {} and is not bound read-only over {}",
						inner_source.display(),
						outer_source.display(),
						exposed.display(),
					)));
				}
			}
		}
		Ok(Self {
			writable,
			readonly,
		})
	}
}

fn validate_root(path: &Path) -> Result<()> {
	if !path.is_absolute() {
		return Err(Error::Chat(format!(
			"sandbox root must be an absolute path: {}",
			path.display()
		)));
	}
	if path.parent().is_none() {
		return Err(Error::Chat("sandbox root cannot be the filesystem root".to_string()));
	}
	Ok(())
}

/// One sandboxed run: the exposed roots, whether the command keeps the
/// network and where it starts. `disable_userns` caps user namespaces at
/// one inside the sandbox; commands that create user namespaces of their
/// own (Chrome's renderer sandbox) run with it off.
pub struct SandboxSpec {
	pub roots: SandboxRoots,
	pub network: bool,
	pub chdir: PathBuf,
	pub disable_userns: bool,
}

/// What a sandboxed command produced. Output is capped at
/// [`MAX_OUTPUT_BYTES`] each; the `*_truncated` flags say whether more
/// output existed than the cap allowed.
#[derive(Clone)]
pub struct SandboxOutcome {
	pub stdout: Vec<u8>,
	pub stderr: Vec<u8>,
	pub stdout_truncated: bool,
	pub stderr_truncated: bool,
	pub timed_out: bool,
	pub exit_code: Option<i32>,
}

/// Sandbox failures that are not the command's own failure (which shows up
/// as a non-zero [`SandboxOutcome::exit_code`] plus its stderr).
#[derive(Debug)]
pub enum SandboxError {
	/// bubblewrap is not installed (running from source on macOS).
	NoSandbox,
	/// The sandbox could not start or be waited on.
	Failed(String),
}

impl std::fmt::Display for SandboxError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::NoSandbox => f.write_str("no sandbox available: install bubblewrap (bwrap)"),
			Self::Failed(reason) => write!(f, "sandbox failed: {reason}"),
		}
	}
}

impl From<SandboxError> for Error {
	fn from(e: SandboxError) -> Self {
		Error::Chat(format!("sandbox error: {e}"))
	}
}

/// Whether bubblewrap is installed, so tests can skip sandbox runs on
/// machines without it (macOS development).
pub fn available() -> bool {
	discover().is_ok()
}

/// Discovery order: `bwrap` on `PATH`, then standard install locations.
fn discover() -> std::result::Result<PathBuf, SandboxError> {
	if let Ok(path_var) = env::var("PATH") {
		for dir in env::split_paths(&path_var) {
			let candidate = dir.join("bwrap");
			if candidate.is_file() {
				return Ok(candidate);
			}
		}
	}
	for candidate in BWRAP_STANDARD_PATHS {
		// foxguard: ignore[rs/no-path-traversal]
		// candidate comes from the compile-time standard path table
		let path = PathBuf::from(candidate);
		if path.is_file() {
			return Ok(path);
		}
	}
	Err(SandboxError::NoSandbox)
}

/// Builds the full `bwrap` argument list for one run: an empty root with
/// only the system directories, an executable tmpfs `/tmp` (for
/// `python3 -m venv` scripts), the tool roots bound at their destinations
/// (writable first, then read-only so a narrowing overlay shadows the parent
/// bind) and the command. Ancestors of the destinations are created with
/// `--dir` because the root is otherwise empty.
pub fn argv(spec: &SandboxSpec, bwrap: &Path, command: &[String]) -> Vec<String> {
	// --unshare-user is explicit even though unprivileged bwrap creates a
	// user namespace anyway: --disable-userns only accepts an explicitly
	// requested user namespace, and --unshare-all does not satisfy that
	// check (found on the first real sandbox run).
	let mut argv = vec![
		bwrap.to_string_lossy().into_owned(),
		"--unshare-user".to_string(),
		"--unshare-all".to_string(),
	];
	if spec.network {
		argv.push("--share-net".to_string());
	}
	// --disable-userns sets max_user_namespaces to 1 inside the sandbox, so
	// a compromised command cannot create further user namespaces of its
	// own (per-userns sysctl, kernel 5.14+). Chrome must not set it: its
	// renderer sandbox creates user namespaces inside the outer namespace.
	if spec.disable_userns {
		argv.push("--disable-userns".to_string());
	}
	argv.extend([
		// --new-session is deliberately not used: setsid fails for a
		// process group leader (the runner needs its own process group for
		// the whole-tree kill) and the server has no controlling terminal,
		// so the TIOCSTI protection it adds cannot be reached anyway.
		"--die-with-parent".to_string(),
		"--clearenv".to_string(),
		"--setenv".to_string(),
		"PATH".to_string(),
		"/usr/local/bin:/usr/bin:/bin".to_string(),
		"--setenv".to_string(),
		"HOME".to_string(),
		"/tmp".to_string(),
		"--ro-bind".to_string(),
		"/usr".to_string(),
		"/usr".to_string(),
		"--symlink".to_string(),
		"usr/bin".to_string(),
		"/bin".to_string(),
		"--symlink".to_string(),
		"usr/lib".to_string(),
		"/lib".to_string(),
		"--symlink".to_string(),
		"usr/lib64".to_string(),
		"/lib64".to_string(),
		"--ro-bind".to_string(),
		"/etc".to_string(),
		"/etc".to_string(),
		"--proc".to_string(),
		"/proc".to_string(),
		"--dev".to_string(),
		"/dev".to_string(),
		"--tmpfs".to_string(),
		"/tmp".to_string(),
	]);

	// Ancestors of the mounts must exist inside the empty root before the
	// binds can mount there. --dir creates them empty and sandbox-only.
	let mut mounts: Vec<(&PathBuf, &PathBuf, bool)> = spec
		.roots
		.writable
		.iter()
		.map(|(source, destination)| (source, destination, false))
		.chain(spec.roots.readonly.iter().map(|(source, dest)| (source, dest, true)))
		.collect();
	let mut dirs: Vec<String> = Vec::new();
	for (_, destination, _) in &mounts {
		let mut parent = destination.parent();
		while let Some(dir) = parent {
			if dir != Path::new("/") {
				let name = dir.to_string_lossy().into_owned();
				if !dirs.contains(&name) {
					dirs.push(name);
				}
			}
			parent = dir.parent();
		}
	}
	dirs.sort();
	for dir in dirs {
		argv.push("--dir".to_string());
		argv.push(dir);
	}
	for (source, destination, readonly) in mounts {
		argv.push(if readonly {
			"--ro-bind".to_string()
		} else {
			"--bind".to_string()
		});
		argv.push(source.to_string_lossy().into_owned());
		argv.push(destination.to_string_lossy().into_owned());
	}

	argv.push("--chdir".to_string());
	argv.push(spec.chdir.to_string_lossy().into_owned());
	argv.push("--".to_string());
	argv.extend(command.iter().cloned());
	argv
}

/// Runs `command` inside the sandbox with a timeout, killing the sandbox's
/// whole process group (bubblewrap, the pid-1 reaper, the command and
/// everything it spawned) when the timeout hits. The capped output is
/// returned even when the command timed out or exited non-zero; setup
/// failures of bwrap itself surface as [`SandboxError::Failed`].
pub fn run(spec: SandboxSpec, command: Vec<String>, timeout: Duration) -> Result<SandboxOutcome> {
	let bwrap = discover()?;
	run_argv(argv(&spec, &bwrap, &command), timeout)
}

/// Runs an already-built argument list with a timeout and an output cap.
/// Used directly by tests; production calls go through [`run`].
fn run_argv(argv: Vec<String>, timeout: Duration) -> Result<SandboxOutcome> {
	// foxguard: ignore[rs/no-command-injection]
	// argv[0] is the discovered bwrap binary and every other entry goes
	// through .arg — no shell.
	let mut command = Command::new(&argv[0]);
	command.args(&argv[1..]);
	// Own process group so the timeout kills the sandbox's whole process
	// tree, not just the monitor process bubblewrap leaves behind.
	command.process_group(0);
	let mut child = command
		.stdin(Stdio::null())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
		.map_err(|e| SandboxError::Failed(format!("cannot start the sandbox: {e}")))?;

	let stdout_reader = spawn_reader(child.stdout.take());
	let stderr_reader = spawn_reader(child.stderr.take());

	let started = Instant::now();
	let mut timed_out = false;
	let status = loop {
		match child.try_wait() {
			Ok(Some(status)) => break Some(status),
			Ok(None) if started.elapsed() >= timeout => {
				kill_sandbox(&mut child);
				timed_out = true;
				break None;
			},
			Ok(None) => thread::sleep(POLL),
			Err(e) => {
				kill_sandbox(&mut child);
				let _ = child.wait();
				return Err(
					SandboxError::Failed(format!("cannot wait for the sandbox: {e}")).into()
				);
			},
		}
	};
	if status.is_none() {
		// Reap the killed process before joining the output readers.
		let _ = child.wait();
	}
	let (stdout, stdout_truncated) = stdout_reader.join().unwrap_or((Vec::new(), false));
	let (stderr, stderr_truncated) = stderr_reader.join().unwrap_or((Vec::new(), false));

	Ok(SandboxOutcome {
		stdout,
		stderr,
		stdout_truncated,
		stderr_truncated,
		timed_out,
		exit_code: status.as_ref().and_then(|s| s.code()),
	})
}

/// Reads one output pipe up to [`MAX_OUTPUT_BYTES`], discarding the rest
/// while still draining the pipe so the command cannot block on a full
/// buffer.
fn spawn_reader<R: Read + Send + 'static>(pipe: Option<R>) -> thread::JoinHandle<(Vec<u8>, bool)> {
	thread::spawn(move || {
		let mut collected = Vec::new();
		let mut truncated = false;
		if let Some(mut pipe) = pipe {
			let mut chunk = [0u8; 8192];
			loop {
				match pipe.read(&mut chunk) {
					Ok(0) => break,
					Ok(n) => {
						if collected.len() < MAX_OUTPUT_BYTES {
							let take = (MAX_OUTPUT_BYTES - collected.len()).min(n);
							collected.extend_from_slice(&chunk[..take]);
							if take < n {
								truncated = true;
							}
						} else {
							truncated = true;
						}
					},
					Err(_) => break,
				}
			}
		}
		(collected, truncated)
	})
}

/// Kills the sandbox's whole process group; the direct child is reaped by
/// the caller.
fn kill_sandbox(child: &mut Child) {
	if let Ok(pid) = i32::try_from(child.id()) {
		let _ = killpg(Pid::from_raw(pid), Signal::SIGKILL);
	}
	let _ = child.kill();
}

#[cfg(test)]
#[path = "sandbox.test.rs"]
mod test;
