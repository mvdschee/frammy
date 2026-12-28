use super::*;
use crate::{Error, Result, utils::TestDir};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use nix::sys::signal::kill as signal_kill;
use std::{
	collections::HashMap,
	fs,
	io::{Cursor, ErrorKind, Write},
	net::TcpListener,
	os::unix::fs::PermissionsExt,
	sync::{
		Arc,
		atomic::{AtomicBool, AtomicUsize, Ordering},
	},
};

/// A real 1x1 transparent PNG so the image sniffer recognises the bytes.
const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn png() -> Result<Vec<u8>> {
	BASE64.decode(PNG_B64).map_err(|_| Error::Config("invalid test PNG fixture".to_string()))
}

fn solid_png(rgb: [u8; 3]) -> Result<Vec<u8>> {
	let pixels = RgbImage::from_pixel(100, 100, Rgb(rgb));
	let mut bytes = Vec::new();
	DynamicImage::ImageRgb8(pixels)
		.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
		.map_err(|e| Error::Chat(format!("cannot encode test PNG: {e}")))?;
	Ok(bytes)
}

fn pixel_at(png: &[u8], x: u32, y: u32) -> Result<[u8; 3]> {
	let rendered = image::load_from_memory(png)
		.map_err(|e| Error::Chat(format!("cannot decode screenshot: {e}")))?
		.to_rgb8();
	let pixel = rendered.get_pixel(x, y);
	Ok([pixel[0], pixel[1], pixel[2]])
}

fn write_script(dir: &TestDir, name: &str, body: &str) -> Result<PathBuf> {
	let path = dir.path().join(name);
	fs::write(&path, body)?;
	let mut permissions = fs::metadata(&path)?.permissions();
	permissions.set_mode(0o755);
	fs::set_permissions(&path, permissions)?;
	Ok(path)
}

fn screenshot_page(dir: &TestDir) -> Result<SafePath> {
	let page = dir.path().join("index.html");
	fs::write(&page, "<!doctype html><h1>hello</h1>")?;
	SafePath::new(&page.to_string_lossy())
}

fn fake_browser_script(dir: &TestDir, fixture: &Path) -> Result<PathBuf> {
	let body = format!(
		r#"#!/bin/sh
out=""
for arg in "$@"; do
  case "$arg" in
    --screenshot=*) out="${{arg#--screenshot=}}" ;;
  esac
done
cp "{}" "$out"
"#,
		fixture.display()
	);
	write_script(dir, "fake-browser", &body)
}

fn canary_browser() -> Option<Browser> {
	match discover() {
		Ok(browser) => Some(browser),
		Err(_) => {
			eprintln!("skipping Chrome canary test: no chrome-headless-shell available");
			None
		},
	}
}

#[test]
fn dimension_types_validate_bounds() -> Result<()> {
	assert!(ScreenshotWidth::try_new(0).is_err());
	assert!(ScreenshotWidth::try_new(MAX_DIMENSION + 1).is_err());
	assert!(ScreenshotHeight::try_new(0).is_err());
	assert!(ScreenshotHeight::try_new(MAX_DIMENSION + 1).is_err());

	let width = ScreenshotWidth::try_new(DEFAULT_WIDTH)?;
	assert_eq!(width.value(), DEFAULT_WIDTH);
	let height = ScreenshotHeight::try_new(DEFAULT_HEIGHT)?;
	assert_eq!(height.value(), DEFAULT_HEIGHT);
	Ok(())
}

#[test]
fn discover_honors_env_overrides_and_chrome_paths() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-discovery")?;
	let custom = dir.path().join("custom-renderer");
	fs::write(&custom, "")?;
	let chrome = dir.path().join("chrome-headless-shell");
	fs::write(&chrome, "")?;
	let standard_dir = dir.child("opt")?;
	let standard_chrome = standard_dir.join("chrome-headless-shell");
	fs::write(&standard_chrome, "")?;

	// SCREENSHOT_BIN wins over PATH and standard paths
	let env: HashMap<&str, String> =
		HashMap::from([("SCREENSHOT_BIN", custom.to_string_lossy().to_string())]);
	let browser = discover_with(&|key| env.get(key).cloned(), Some(dir.path_str().as_ref()), &[])?;
	assert_eq!(browser.binary, custom);

	// CHROME_HEADLESS_SHELL_BIN is used when SCREENSHOT_BIN is unset
	let env: HashMap<&str, String> =
		HashMap::from([("CHROME_HEADLESS_SHELL_BIN", custom.to_string_lossy().to_string())]);
	let browser = discover_with(&|key| env.get(key).cloned(), Some(dir.path_str().as_ref()), &[])?;
	assert_eq!(browser.binary, custom);

	// The removed Ladybird override is no longer a discovery input
	let env: HashMap<&str, String> =
		HashMap::from([("LADYBIRD_BIN", custom.to_string_lossy().to_string())]);
	let err = discover_with(&|key| env.get(key).cloned(), None, &[]);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("no browser available")),
		_ => return Err(Error::Chat("expected a no-browser error".to_string())),
	}

	// a PATH hit finds chrome-headless-shell
	let browser = discover_with(&|_| None, Some(dir.path_str().as_ref()), &[])?;
	assert_eq!(browser.binary, chrome);

	// standard paths are checked when PATH has no hit
	let standard = standard_chrome.to_string_lossy().to_string();
	let browser = discover_with(&|_| None, Some(""), &[standard.as_str()])?;
	assert_eq!(browser.binary, standard_chrome);

	// an override pointing at a missing file is a clear tool error
	let env: HashMap<&str, String> = HashMap::from([(
		"SCREENSHOT_BIN",
		dir.path().join("missing").to_string_lossy().to_string(),
	)]);
	let err = discover_with(&|key| env.get(key).cloned(), None, &[]);
	match err {
		Err(Error::Chat(message)) => {
			assert!(message.contains("SCREENSHOT_BIN does not point to an existing file"));
		},
		_ => return Err(Error::Chat("expected a missing-binary error".to_string())),
	}
	Ok(())
}

#[test]
fn discover_reports_missing_browser() -> Result<()> {
	let err = discover_with(&|_| None, Some(""), &[]);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("no browser available")),
		_ => return Err(Error::Chat("expected a no-browser error".to_string())),
	}
	Ok(())
}

#[test]
fn find_binary_searches_path_then_standard_paths() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-find")?;
	let chrome = dir.path().join("chrome-headless-shell");
	fs::write(&chrome, "")?;

	let from_path = find_binary(Some(dir.path_str().as_ref()), &[]);
	assert_eq!(from_path, Some(chrome));

	let standard_dir = dir.child("usr-local-bin")?;
	let standard_chrome = standard_dir.join("chrome-headless-shell");
	fs::write(&standard_chrome, "")?;
	let standard = standard_chrome.to_string_lossy().to_string();
	let from_standard = find_binary(Some(""), &[standard.as_str()]);
	assert_eq!(from_standard, Some(standard_chrome));

	let missing = find_binary(Some(""), &[]);
	assert_eq!(missing, None);
	Ok(())
}

#[test]
fn browser_command_keeps_the_sandbox_and_network_blocked() -> Result<()> {
	let output = SafePath::new("/tmp/render-test/screenshot.png")?;
	let profile = SafePath::new("/tmp/render-test/profile")?;
	let width = ScreenshotWidth::try_new(640)?;
	let height = ScreenshotHeight::try_new(480)?;
	let binary = Path::new("/bin/true");

	let command =
		browser_command(binary, "file:///tmp/index.html", &output, &profile, width, height);
	let args: Vec<String> =
		command.get_args().map(|arg| arg.to_string_lossy().to_string()).collect();
	assert!(args.contains(&"--screenshot=/tmp/render-test/screenshot.png".to_string()));
	assert!(args.contains(&"--window-size=640,480".to_string()));
	assert!(args.contains(&"--hide-scrollbars".to_string()));
	assert!(args.contains(&"--user-data-dir=/tmp/render-test/profile".to_string()));
	// untrusted model-written pages stay offline: no DNS, all HTTP(S) through
	// a dead proxy (loopback included)
	assert!(args.contains(&"--host-resolver-rules=MAP * ~NOTFOUND".to_string()));
	assert!(args.contains(&"--proxy-server=http://127.0.0.1:9".to_string()));
	assert!(args.contains(&"--proxy-bypass-list=<-loopback>".to_string()));
	assert!(args.contains(&"--disable-dev-shm-usage".to_string()));
	assert_eq!(args.last().map(String::as_str), Some("file:///tmp/index.html"));
	// Chrome keeps its sandbox as the nonroot container user
	assert!(!args.iter().any(|arg| arg == "--no-sandbox"));
	Ok(())
}

#[test]
fn file_url_percent_encodes_the_page_name() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-url")?;
	let page_path = dir.path().join("my page.html");
	fs::write(&page_path, "<h1>hello</h1>")?;
	let page = SafePath::new(&page_path.to_string_lossy())?;

	let url = file_url(&page)?;
	assert!(url.starts_with("file:///"));
	assert!(url.ends_with("my%20page.html"));
	Ok(())
}

#[test]
fn capture_reads_the_png() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-capture")?;
	let fixture = dir.path().join("fixture.png");
	fs::write(&fixture, png()?)?;
	let script = fake_browser_script(&dir, &fixture)?;
	let page = screenshot_page(&dir)?;
	let width = ScreenshotWidth::try_new(320)?;
	let height = ScreenshotHeight::try_new(200)?;

	let browser = Browser {
		binary: script,
	};
	let shot = capture_with(&browser, &page, width, height)?;
	assert_eq!(shot.png, png()?);
	Ok(())
}

#[test]
fn capture_reports_browser_failures() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-failures")?;
	let page = screenshot_page(&dir)?;
	let width = ScreenshotWidth::try_new(320)?;
	let height = ScreenshotHeight::try_new(200)?;

	// a non-zero exit is an error
	let script = write_script(&dir, "failing", "#!/bin/sh\nexit 3\n")?;
	let browser = Browser {
		binary: script,
	};
	let err = capture_with(&browser, &page, width, height);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("failed")),
		_ => return Err(Error::Chat("expected a failed-browser error".to_string())),
	}

	// exit 0 with no file is an error
	let script = write_script(&dir, "silent", "#!/bin/sh\nexit 0\n")?;
	let browser = Browser {
		binary: script,
	};
	let err = capture_with(&browser, &page, width, height);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("did not produce a screenshot")),
		_ => return Err(Error::Chat("expected a missing-output error".to_string())),
	}

	// a non-PNG output is rejected
	let text_fixture = dir.path().join("not-a-png.txt");
	fs::write(&text_fixture, "plain text")?;
	let script = fake_browser_script(&dir, &text_fixture)?;
	let browser = Browser {
		binary: script,
	};
	let err = capture_with(&browser, &page, width, height);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("did not produce a PNG")),
		_ => return Err(Error::Chat("expected an invalid-output error".to_string())),
	}
	Ok(())
}

#[test]
fn run_with_timeout_kills_a_hung_browser() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-timeout")?;
	let script = write_script(&dir, "hang", "#!/bin/sh\nexec sleep 30\n")?;

	// foxguard: ignore[rs/no-command-injection]
	// test-only script created in the test's own temp directory
	let mut command = Command::new(&script);
	let started = Instant::now();
	let result = run_with_timeout(&mut command, Duration::from_millis(100));
	assert!(started.elapsed() < Duration::from_secs(5));

	match result {
		Err(Error::Chat(message)) => assert!(message.contains("timed out")),
		_ => return Err(Error::Chat("expected a timeout error".to_string())),
	}
	Ok(())
}

#[test]
fn run_with_timeout_kills_the_browser_process_tree() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-tree")?;
	let pid_file = dir.path().join("grandchild.pid");
	let script = write_script(
		&dir,
		"hang-tree",
		&format!("#!/bin/sh\n( exec sleep 30 ) &\necho $! > \"{}\"\nwait\n", pid_file.display()),
	)?;

	// foxguard: ignore[rs/no-command-injection]
	// test-only script created in the test's own temp directory
	let mut command = Command::new(&script);
	let result = run_with_timeout(&mut command, Duration::from_millis(1500));
	match result {
		Err(Error::Chat(message)) => assert!(message.contains("timed out")),
		_ => return Err(Error::Chat("expected a timeout error".to_string())),
	}

	let pid: i32 = fs::read_to_string(&pid_file)?
		.trim()
		.parse()
		.map_err(|_| Error::Chat("invalid grandchild pid".to_string()))?;
	let deadline = Instant::now() + Duration::from_secs(2);
	loop {
		if signal_kill(Pid::from_raw(pid), None).is_err() {
			break;
		}
		if Instant::now() >= deadline {
			return Err(Error::Chat("grandchild browser process survived the timeout".to_string()));
		}
		thread::sleep(Duration::from_millis(20));
	}
	Ok(())
}

#[test]
fn temp_dir_is_removed_on_drop() -> Result<()> {
	let temp = TempDir::create()?;
	let path = std::path::PathBuf::from(&temp.base);
	assert!(path.is_dir());
	assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o700);
	drop(temp);
	assert!(!path.exists());
	Ok(())
}

#[test]
fn chrome_canary_loads_a_file_outside_the_workspace() -> Result<()> {
	let Some(browser) = canary_browser() else {
		return Ok(());
	};
	let dir = TestDir::named("frammy-screenshot-canary-file")?;
	let workspace = dir.child("workspace")?;
	let outside = dir.child("outside")?;
	let canary = outside.join("canary.png");
	fs::write(&canary, solid_png([255, 0, 0])?)?;
	let canary_url = Url::from_file_path(&canary)
		.map_err(|_| Error::Chat("cannot build canary file URL".to_string()))?;
	let page_path = workspace.join("index.html");
	fs::write(
		&page_path,
		format!(
			"<!doctype html><style>body{{margin:0}}</style><img src=\"{canary_url}\" width=\"100\" height=\"100\">"
		),
	)?;

	let page = SafePath::new(&page_path.to_string_lossy())?;
	let shot = capture_with(
		&browser,
		&page,
		ScreenshotWidth::try_new(200)?,
		ScreenshotHeight::try_new(200)?,
	)?;
	let pixel = pixel_at(&shot.png, 50, 50)?;
	// Recorded chrome-headless-shell 159 behavior: a file:// page loads
	// file:// subresources from outside the workspace. This is the accepted
	// residual risk until preview rendering runs in a microVM; the test fails
	// loudly if Chrome changes so the documented behavior stays accurate.
	assert_eq!(
		pixel,
		[255, 0, 0],
		"recorded Chrome behavior changed: outside-workspace file was not loaded"
	);
	Ok(())
}

#[test]
fn chrome_canary_cannot_reach_a_loopback_http_endpoint() -> Result<()> {
	let Some(browser) = canary_browser() else {
		return Ok(());
	};
	let dir = TestDir::named("frammy-screenshot-canary-http")?;
	let workspace = dir.child("workspace")?;

	let listener = TcpListener::bind("127.0.0.1:0")
		.map_err(|e| Error::Chat(format!("cannot bind canary endpoint: {e}")))?;
	let port = listener
		.local_addr()
		.map_err(|e| Error::Chat(format!("cannot read canary address: {e}")))?
		.port();
	listener
		.set_nonblocking(true)
		.map_err(|e| Error::Chat(format!("cannot configure canary endpoint: {e}")))?;

	let stop = Arc::new(AtomicBool::new(false));
	let hits = Arc::new(AtomicUsize::new(0));
	let stop_thread = Arc::clone(&stop);
	let hits_thread = Arc::clone(&hits);
	let server = thread::spawn(move || {
		while !stop_thread.load(Ordering::SeqCst) {
			match listener.accept() {
				Ok((mut stream, _)) => {
					hits_thread.fetch_add(1, Ordering::SeqCst);
					let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
				},
				Err(e) if e.kind() == ErrorKind::WouldBlock => {
					thread::sleep(Duration::from_millis(10));
				},
				Err(_) => break,
			}
		}
	});

	let page_path = workspace.join("index.html");
	fs::write(
		&page_path,
		format!(
			"<!doctype html><style>body{{margin:0}}</style><script>fetch('http://127.0.0.1:{port}/canary').catch(() => {{}})</script><img src=\"http://127.0.0.1:{port}/canary.png\" width=\"100\" height=\"100\">"
		),
	)?;
	let page = SafePath::new(&page_path.to_string_lossy())?;
	let result = capture_with(
		&browser,
		&page,
		ScreenshotWidth::try_new(200)?,
		ScreenshotHeight::try_new(200)?,
	);
	thread::sleep(Duration::from_millis(100));
	stop.store(true, Ordering::SeqCst);
	let _ = server.join();
	result?;

	// Recorded behavior: the dead proxy and resolver rules prevent any request
	// from reaching a loopback HTTP endpoint.
	assert_eq!(
		hits.load(Ordering::SeqCst),
		0,
		"recorded Chrome behavior changed: a loopback HTTP endpoint was reached"
	);
	Ok(())
}
