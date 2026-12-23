use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT_MS: u64 = 30_000;
const DEFAULT_WIDTH: u32 = 1280;
const DEFAULT_HEIGHT: u32 = 800;

fn main() {
	let args: Vec<String> = env::args().skip(1).collect();
	if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
		print_usage();
		std::process::exit(if args.is_empty() {
			2
		} else {
			0
		});
	}

	let result = match args[0].as_str() {
		"compare" => run_compare(&args[1..]),
		engine @ ("ladybird" | "servo") => run_single(engine, &args[1..]),
		other => Err(format!("unknown engine '{other}'")),
	};

	if let Err(error) = result {
		eprintln!("error: {error}");
		std::process::exit(1);
	}
}

fn print_usage() {
	eprintln!(
		"Usage:
  screenshot-spike <ladybird|servo> <url-or-html-file> <out.png> [width] [height]
  screenshot-spike compare [url-or-html-file] [runs] [width] [height]

Environment overrides:
  LADYBIRD_BIN  path to Ladybird binary
  SERVO_BIN     path to servoshell/servo binary"
	);
}

fn run_single(engine: &str, args: &[String]) -> Result<(), String> {
	let url = args.first().ok_or("missing url")?;
	// foxguard: ignore[rs/no-path-traversal]
	// local spike CLI: the output path is supplied by the caller, not used as a server path
	let out = PathBuf::from(args.get(1).ok_or("missing output path")?);
	let width = parse_dim(args.get(2), DEFAULT_WIDTH)?;
	let height = parse_dim(args.get(3), DEFAULT_HEIGHT)?;
	let url = resolve_url(url);

	let shot = capture(engine, &url, &out, width, height)?;
	println!(
		"{:<9} {:>4}x{:<4} {:>6} ms {:>8} B  {}",
		shot.engine,
		shot.width,
		shot.height,
		shot.elapsed_ms,
		shot.bytes,
		out.display()
	);
	Ok(())
}

fn run_compare(args: &[String]) -> Result<(), String> {
	let url_arg = args.first().cloned().unwrap_or_else(|| fixture_path().display().to_string());
	let runs: usize = match args.get(1) {
		Some(value) => value.parse().map_err(|_| "runs must be a number")?,
		None => 3,
	};
	let width = parse_dim(args.get(2), DEFAULT_WIDTH)?;
	let height = parse_dim(args.get(3), DEFAULT_HEIGHT)?;
	let url = resolve_url(&url_arg);

	let out_dir = PathBuf::from("out");
	fs::create_dir_all(&out_dir).map_err(|error| format!("could not create out dir: {error}"))?;

	println!("url: {url}");
	println!("viewport: {width}x{height}, runs per engine: {runs}");
	println!();

	let mut failed = false;
	for engine in ["ladybird", "servo"] {
		let mut samples = Vec::with_capacity(runs);
		let mut out = None;
		for run in 0..runs {
			let path = out_dir.join(format!("{engine}-{}.png", run + 1));
			match capture(engine, &url, &path, width, height) {
				Ok(shot) => {
					println!(
						"{:<9} {:>4}x{:<4} {:>6} ms {:>8} B  {}",
						shot.engine,
						shot.width,
						shot.height,
						shot.elapsed_ms,
						shot.bytes,
						path.display()
					);
					samples.push(shot.elapsed_ms);
					out = Some(path);
				},
				Err(error) => {
					println!("{engine:<9} failed: {error}");
					failed = true;
					break;
				},
			}
		}
		if let Some(path) = out
			&& samples.len() > 1
		{
			let sum: u128 = samples.iter().sum();
			println!(
				"  avg {} ms over {} runs ({}), output {}",
				sum / samples.len() as u128,
				samples.len(),
				samples.iter().map(|ms| format!("{ms} ms")).collect::<Vec<_>>().join(", "),
				path.display()
			);
		}
		println!();
	}

	if failed {
		eprintln!("one or more engines failed");
		std::process::exit(1);
	}
	Ok(())
}

struct Shot {
	engine: &'static str,
	width: u32,
	height: u32,
	bytes: u64,
	elapsed_ms: u128,
}

fn capture(engine: &str, url: &str, out: &Path, width: u32, height: u32) -> Result<Shot, String> {
	if let Some(parent) = out.parent()
		&& !parent.as_os_str().is_empty()
	{
		fs::create_dir_all(parent)
			.map_err(|error| format!("could not create output directory: {error}"))?;
	}
	let _ = fs::remove_file(out);

	let started = Instant::now();
	let mut command = match engine {
		"ladybird" => {
			let bin = find_binary(
				"LADYBIRD_BIN",
				&["ladybird", "Ladybird"],
				&[
					"/Applications/Ladybird.app/Contents/MacOS/Ladybird",
					"/Applications/Ladybird.app/Contents/MacOS/Hub",
				],
			)?;
			// foxguard: ignore[rs/no-command-injection]
			// binary comes from find_binary (env/PATH); args go through .arg, no shell
			let mut command = Command::new(bin);
			command
				.arg("--headless=screenshot")
				.arg("--screenshot-path")
				.arg(out)
				.arg("--window-width")
				.arg(width.to_string())
				.arg("--window-height")
				.arg(height.to_string())
				.arg("--temporary-profile")
				.arg(url);
			command
		},
		"servo" => {
			let bin = find_binary(
				"SERVO_BIN",
				&["servoshell", "servo"],
				&[
					"/Applications/Servo.app/Contents/MacOS/servoshell",
					"/Volumes/Servo/Servo.app/Contents/MacOS/servoshell",
				],
			)?;
			// foxguard: ignore[rs/no-command-injection]
			// binary comes from find_binary (env/PATH); args go through .arg, no shell
			let mut command = Command::new(bin);
			command
				.arg("--headless")
				.arg("--output")
				.arg(out)
				.arg("--window-size")
				.arg(format!("{width}x{height}"))
				.arg("--exit")
				.arg("--temporary-storage")
				.arg(url);
			command
		},
		other => return Err(format!("unknown engine '{other}'")),
	};

	let output = run_with_timeout(&mut command, Duration::from_millis(TIMEOUT_MS))?;
	let elapsed_ms = started.elapsed().as_millis();

	if !output.status.success() {
		let stderr = String::from_utf8_lossy(&output.stderr);
		let tail: String = stderr.lines().rev().take(5).collect::<Vec<_>>().join("\n");
		return Err(format!("process exited with {}: {tail}", output.status));
	}

	let png = fs::read(out).map_err(|error| format!("no screenshot produced: {error}"))?;
	let (png_width, png_height) = png_dimensions(&png)?;
	if png_width != width || png_height != height {
		eprintln!(
			"warning: requested {width}x{height}, got {png_width}x{png_height} from {engine}"
		);
	}

	Ok(Shot {
		engine: if engine == "ladybird" {
			"ladybird"
		} else {
			"servo"
		},
		width: png_width,
		height: png_height,
		bytes: png.len() as u64,
		elapsed_ms,
	})
}

fn run_with_timeout(
	command: &mut Command,
	timeout: Duration,
) -> Result<std::process::Output, String> {
	let mut child = command
		.stdin(Stdio::null())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
		.map_err(|error| format!("could not start process: {error}"))?;

	let started = Instant::now();
	loop {
		match child.try_wait() {
			Ok(Some(_)) => break,
			Ok(None) if started.elapsed() >= timeout => {
				let _ = child.kill();
				let _ = child.wait();
				return Err(format!("timed out after {} ms", timeout.as_millis()));
			},
			Ok(None) => thread::sleep(Duration::from_millis(20)),
			Err(error) => return Err(format!("could not wait for process: {error}")),
		}
	}

	child.wait_with_output().map_err(|error| format!("could not read process output: {error}"))
}

fn find_binary(
	env_var: &str,
	path_names: &[&str],
	fallback_paths: &[&str],
) -> Result<PathBuf, String> {
	if let Ok(value) = env::var(env_var) {
		// foxguard: ignore[rs/no-path-traversal]
		// local CLI override: any executable path set by the caller is intentional
		let path = PathBuf::from(value);
		if path.is_file() {
			return Ok(path);
		}
		return Err(format!("{env_var} points to a missing file"));
	}

	if let Ok(path) = env::var("PATH") {
		for dir in env::split_paths(&path) {
			for name in path_names {
				let candidate = dir.join(name);
				if candidate.is_file() {
					return Ok(candidate);
				}
			}
		}
	}

	for candidate in fallback_paths {
		// foxguard: ignore[rs/no-path-traversal]
		// candidate comes from the compile-time fallback path list
		let path = PathBuf::from(candidate);
		if path.is_file() {
			return Ok(path);
		}
	}

	Err(format!("no binary found (set {env_var} or install one of: {})", path_names.join(", ")))
}

fn resolve_url(input: &str) -> String {
	// foxguard: ignore[rs/no-path-traversal]
	// local spike CLI: the argument is the caller's own page file or URL
	let path = Path::new(input);
	if !path.exists() {
		return input.to_string();
	}
	let absolute = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
	let encoded = absolute.to_string_lossy().replace('%', "%25").replace(' ', "%20");
	format!("file://{encoded}")
}

fn fixture_path() -> PathBuf {
	let local = PathBuf::from("fixture/index.html");
	if local.is_file() {
		return local;
	}
	PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixture/index.html")
}

fn parse_dim(arg: Option<&String>, default: u32) -> Result<u32, String> {
	match arg {
		None => Ok(default),
		Some(value) => {
			let parsed: u32 = value.parse().map_err(|_| format!("invalid dimension '{value}'"))?;
			if parsed == 0 {
				return Err("dimension must be > 0".to_string());
			}
			Ok(parsed)
		},
	}
}

fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
	if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
		return Err("output is not a PNG".to_string());
	}
	let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
	let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
	Ok((width, height))
}
