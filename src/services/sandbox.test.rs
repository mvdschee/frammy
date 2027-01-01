use super::*;
use std::time::Instant;

fn spec(writable: &[&str], readonly: &[(&str, &str)], network: bool) -> SandboxSpec {
	spec_with_userns(writable, readonly, network, true)
}

fn spec_with_userns(
	writable: &[&str],
	readonly: &[(&str, &str)],
	network: bool,
	disable_userns: bool,
) -> SandboxSpec {
	SandboxSpec {
		roots: SandboxRoots::new(
			// foxguard: ignore[rs/no-path-traversal]
			// test fixture paths come from fixed literals in this module
			writable.iter().map(|path| (PathBuf::from(path), PathBuf::from(path))).collect(),
			readonly
				.iter()
				.map(|(source, dest)| (PathBuf::from(source), PathBuf::from(dest)))
				.collect(),
		)
		.unwrap(),
		network,
		chdir: PathBuf::from(writable.first().copied().unwrap_or("/tmp")),
		disable_userns,
	}
}

/// (readonly, source, destination) for every bind in the argv.
fn bind_args(argv: &[String]) -> Vec<(bool, String, String)> {
	let mut out = Vec::new();
	let mut i = 0;
	while i < argv.len() {
		if argv[i] == "--bind" || argv[i] == "--ro-bind" {
			out.push((argv[i] == "--ro-bind", argv[i + 1].clone(), argv[i + 2].clone()));
			i += 3;
		} else {
			i += 1;
		}
	}
	out
}

fn dir_args(argv: &[String]) -> Vec<String> {
	let mut out = Vec::new();
	let mut i = 0;
	while i < argv.len() {
		if argv[i] == "--dir" {
			out.push(argv[i + 1].clone());
			i += 2;
		} else {
			i += 1;
		}
	}
	out
}

const CONVERSATION: &str = "/data/u1/workspaces/c1";
const PROJECT: &str = "/data/u1/projects/p1";
/// The system mounts the sandbox may always contain, besides the roots.
const SYSTEM_DESTS: &[&str] = &["/usr", "/etc", "/proc", "/dev", "/tmp"];
/// Frammy's own secrets that no bind may ever cover.
const SECRETS: &[&str] = &["/data/store.db", "/data/store.key", "/data/u1/memories"];

#[test]
fn argv_binds_only_the_roots_and_system_dirs() {
	let built = argv(
		&spec(&[CONVERSATION], &[(PROJECT, PROJECT)], true),
		Path::new("/usr/bin/bwrap"),
		&["/bin/sh".to_string(), "-c".to_string(), "true".to_string()],
	);

	for (readonly, source, dest) in bind_args(&built) {
		if SYSTEM_DESTS.contains(&dest.as_str()) {
			continue;
		}
		if readonly {
			assert_eq!(source, PROJECT, "unexpected readonly bind source {source}");
			assert_eq!(dest, PROJECT, "unexpected readonly bind destination {dest}");
		} else {
			assert_eq!(source, CONVERSATION, "unexpected writable bind source {source}");
			assert_eq!(dest, CONVERSATION, "unexpected writable bind destination {dest}");
		}
	}

	for dir in dir_args(&built) {
		assert!(
			[CONVERSATION, PROJECT].iter().any(|root| root.starts_with(&dir) && root != &dir),
			"--dir {dir} is not a proper ancestor of a root"
		);
	}
}

#[test]
fn argv_binds_readonly_roots_at_their_destination() {
	let built = argv(
		&spec(&[CONVERSATION], &[(PROJECT, "/project")], false),
		Path::new("/usr/bin/bwrap"),
		&["/bin/sh".to_string()],
	);
	assert!(
		bind_args(&built).contains(&(true, PROJECT.to_string(), "/project".to_string())),
		"the readonly root is not bound at /project"
	);
}

#[test]
fn argv_binds_a_writable_root_at_its_virtual_destination() {
	let built = argv(
		&SandboxSpec {
			roots: SandboxRoots::new(
				vec![
					(PathBuf::from(CONVERSATION), PathBuf::from(CONVERSATION)),
					(PathBuf::from(PROJECT), PathBuf::from("/project")),
				],
				vec![],
			)
			.unwrap(),
			network: true,
			chdir: PathBuf::from(CONVERSATION),
			disable_userns: true,
		},
		Path::new("/usr/bin/bwrap"),
		&["/bin/sh".to_string()],
	);
	let binds = bind_args(&built);
	assert!(binds.contains(&(false, PROJECT.to_string(), "/project".to_string())));
	// the chat root stays bound at its real path too (cwd)
	assert!(binds.contains(&(false, CONVERSATION.to_string(), CONVERSATION.to_string())));
}

#[test]
fn argv_applies_a_readonly_narrowing_overlay_after_the_writable_parent() {
	let attachments = format!("{CONVERSATION}/attachments");
	let built = argv(
		&SandboxSpec {
			roots: SandboxRoots::new(
				vec![(PathBuf::from(CONVERSATION), PathBuf::from(CONVERSATION))],
				vec![
					(PathBuf::from(&attachments), PathBuf::from(&attachments)),
					(PathBuf::from(&attachments), PathBuf::from("/attachments")),
				],
			)
			.unwrap(),
			network: true,
			chdir: PathBuf::from(CONVERSATION),
			disable_userns: true,
		},
		Path::new("/usr/bin/bwrap"),
		&["/bin/sh".to_string()],
	);
	let binds = bind_args(&built);
	let wide = binds
		.iter()
		.position(|bind| !bind.0 && bind.1 == CONVERSATION && bind.2 == CONVERSATION)
		.expect("chat root bind");
	let narrow = binds
		.iter()
		.position(|bind| bind.0 && bind.1 == attachments && bind.2 == attachments)
		.expect("narrowing bind");
	assert!(wide < narrow, "the read-only overlay must be mounted after the parent bind");
}

#[test]
fn argv_never_binds_the_store() {
	for (_, source, _) in bind_args(&argv(
		&spec(&[CONVERSATION], &[(PROJECT, PROJECT)], true),
		Path::new("/usr/bin/bwrap"),
		&["/bin/sh".to_string()],
	)) {
		for secret in SECRETS {
			assert!(
				!secret.starts_with(source.as_str()),
				"bind source {source} covers the secret {secret}"
			);
		}
	}
}

#[test]
fn argv_ends_with_the_command() {
	let built = argv(
		&spec(&[CONVERSATION], &[], false),
		Path::new("/usr/bin/bwrap"),
		&["/bin/echo".to_string(), "hi".to_string()],
	);
	let tail = &built[built.len() - 3..];
	assert_eq!(tail, &["--".to_string(), "/bin/echo".to_string(), "hi".to_string()]);
}

#[test]
fn argv_sets_the_environment() {
	let built = argv(
		&spec(&[CONVERSATION], &[], true),
		Path::new("/usr/bin/bwrap"),
		&["/bin/echo".to_string()],
	);
	assert!(built.contains(&"--clearenv".to_string()));
	assert!(built.contains(&"--disable-userns".to_string()));
	assert!(built.contains(&"--share-net".to_string()));
	// explicit, because --disable-userns requires --unshare-user
	assert!(built.contains(&"--unshare-user".to_string()));
	// ...and omits it for commands that create user namespaces of their
	// own (Chrome's renderer sandbox runs inside the outer namespace).
	assert!(
		!argv(
			&spec_with_userns(&[CONVERSATION], &[], false, false),
			Path::new("/usr/bin/bwrap"),
			&["/bin/echo".to_string()],
		)
		.contains(&"--disable-userns".to_string())
	);
	let mut i = 0;
	let mut set = Vec::new();
	while i < built.len() {
		if built[i] == "--setenv" {
			set.push((built[i + 1].clone(), built[i + 2].clone()));
			i += 3;
		} else {
			i += 1;
		}
	}
	assert!(set.contains(&("PATH".to_string(), "/usr/local/bin:/usr/bin:/bin".to_string())));
	assert!(set.contains(&("HOME".to_string(), "/tmp".to_string())));
}

#[test]
fn argv_omits_the_network_when_off() {
	let built = argv(
		&spec(&[CONVERSATION], &[], false),
		Path::new("/usr/bin/bwrap"),
		&["/bin/echo".to_string()],
	);
	assert!(!built.contains(&"--share-net".to_string()));
	assert!(built.contains(&"--unshare-all".to_string()));
}

#[test]
fn roots_may_not_contain_other_roots() {
	// a writable root containing another writable root is refused
	assert!(
		SandboxRoots::new(
			vec![
				(PathBuf::from("/data/u1"), PathBuf::from("/data/u1")),
				(PathBuf::from(CONVERSATION), PathBuf::from(CONVERSATION)),
			],
			vec![]
		)
		.is_err()
	);
	// a read-only folder nested in a writable root is refused unless it is
	// also bound read-only back over the path the parent exposes
	assert!(
		SandboxRoots::new(
			vec![(PathBuf::from(CONVERSATION), PathBuf::from(CONVERSATION))],
			vec![(
				PathBuf::from(format!("{CONVERSATION}/attachments")),
				PathBuf::from("/attachments")
			)]
		)
		.is_err()
	);
	assert!(
		SandboxRoots::new(
			vec![(PathBuf::from(CONVERSATION), PathBuf::from(CONVERSATION))],
			vec![
				(
					PathBuf::from(format!("{CONVERSATION}/attachments")),
					PathBuf::from(format!("{CONVERSATION}/attachments"))
				),
				(
					PathBuf::from(format!("{CONVERSATION}/attachments")),
					PathBuf::from("/attachments")
				),
			]
		)
		.is_ok()
	);
	// separate writable and read-only roots are fine
	assert!(
		SandboxRoots::new(
			vec![(PathBuf::from(CONVERSATION), PathBuf::from(CONVERSATION))],
			vec![(PathBuf::from(PROJECT), PathBuf::from(PROJECT))]
		)
		.is_ok()
	);
}

#[test]
fn roots_must_be_absolute_and_not_the_root() {
	assert!(
		SandboxRoots::new(
			vec![(PathBuf::from("data/u1/workspaces/c1"), PathBuf::from("data/u1/workspaces/c1"))],
			Vec::new()
		)
		.is_err()
	);
	assert!(SandboxRoots::new(vec![(PathBuf::from("/"), PathBuf::from("/"))], Vec::new()).is_err());
	assert!(
		SandboxRoots::new(Vec::new(), vec![(PathBuf::from(PROJECT), PathBuf::from("project"))])
			.is_err()
	);
}

#[test]
fn timeout_kills_the_sandbox() {
	let started = Instant::now();
	let outcome =
		run_argv(vec!["sleep".to_string(), "30".to_string()], Duration::from_secs(1)).unwrap();
	assert!(outcome.timed_out);
	assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn output_is_capped() {
	let outcome = run_argv(
		vec!["sh".to_string(), "-c".to_string(), "head -c 100000 /dev/zero".to_string()],
		Duration::from_secs(30),
	)
	.unwrap();
	assert_eq!(outcome.stdout.len(), MAX_OUTPUT_BYTES);
	assert!(outcome.stdout_truncated);
	assert!(!outcome.stderr_truncated);
	assert_eq!(outcome.exit_code, Some(0));
}

#[test]
fn bwrap_smoke_when_installed() {
	if discover().is_err() {
		// bubblewrap is Linux-only; skipped on macOS dev machines.
		return;
	}
	let temp = env::temp_dir().join(format!("frammy-sandbox-test-{}", std::process::id()));
	std::fs::create_dir_all(&temp).unwrap();
	std::fs::write(temp.join("marker.txt"), b"inside").unwrap();

	let outcome = run(
		spec(&[temp.to_string_lossy().as_ref()], &[], false),
		vec![
			"/bin/sh".to_string(),
			"-c".to_string(),
			"echo hi && cat marker.txt && test ! -e /app".to_string(),
		],
		Duration::from_secs(30),
	)
	.unwrap();

	assert_eq!(outcome.stdout, b"hi\ninside");
	assert_eq!(outcome.exit_code, Some(0));
	let _ = std::fs::remove_dir_all(&temp);
}
