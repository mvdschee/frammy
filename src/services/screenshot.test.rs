use super::*;
use crate::{
	Error, Result,
	utils::{TestDir, write_test_file},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use std::{
	collections::HashMap,
	fs,
	io::{Cursor, ErrorKind, Write},
	net::{TcpListener, TcpStream, ToSocketAddrs},
	os::unix::fs::PermissionsExt,
	sync::{
		Arc,
		atomic::{AtomicBool, AtomicUsize, Ordering},
	},
	thread,
};
use url::Url;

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

fn screenshot_page(dir: &TestDir) -> Result<SafePath> {
	let page = dir.path().join("index.html");
	fs::write(&page, "<!doctype html><h1>hello</h1>")?;
	SafePath::new(&page.to_string_lossy())
}

fn canary_browser() -> Option<Browser> {
	if !sandbox::available() {
		eprintln!("skipping browser canary test: no bubblewrap available");
		return None;
	}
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
fn browser_command_allows_only_the_capture_server_and_font_hosts() -> Result<()> {
	let output = SafePath::new("/tmp/render-test/screenshot.png")?;
	let profile = SafePath::new("/tmp/render-test/profile")?;
	let width = ScreenshotWidth::try_new(640)?;
	let height = ScreenshotHeight::try_new(480)?;
	let binary = Path::new("/bin/true");

	let args = browser_command(
		binary,
		"http://127.0.0.1:41000/index.html",
		&output,
		&profile,
		width,
		height,
		"127.0.0.1:41000",
	);
	assert!(args.contains(&"--screenshot=/tmp/render-test/screenshot.png".to_string()));
	assert!(args.contains(&"--window-size=640,480".to_string()));
	assert!(args.contains(&"--hide-scrollbars".to_string()));
	assert!(args.contains(&"--user-data-dir=/tmp/render-test/profile".to_string()));
	// untrusted model-written pages still have no DNS or proxy route anywhere
	// except the one-shot capture server and the Google Fonts hosts the
	// preview CSP allows
	assert!(
		args.contains(
			&"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE \
		fonts.googleapis.com, EXCLUDE fonts.gstatic.com, EXCLUDE 127.0.0.1"
				.to_string()
		)
	);
	assert!(args.contains(&"--proxy-server=http://127.0.0.1:9".to_string()));
	assert!(args.contains(
		&"--proxy-bypass-list=<-loopback>;127.0.0.1:41000;fonts.googleapis.com;fonts.gstatic.com"
			.to_string()
	));
	assert!(args.contains(&"--disable-dev-shm-usage".to_string()));
	assert_eq!(args.last().map(String::as_str), Some("http://127.0.0.1:41000/index.html"));
	// Chrome keeps its own sandbox inside the bubblewrap namespace
	assert!(!args.iter().any(|arg| arg == "--no-sandbox"));
	Ok(())
}

#[test]
fn browser_binary_outside_the_system_dirs_gets_its_own_bind() -> Result<()> {
	let usr = Browser {
		binary: PathBuf::from("/usr/local/bin/chrome-headless-shell"),
	};
	assert!(browser_roots(&usr).is_empty());

	let opt = Browser {
		binary: PathBuf::from("/opt/chrome-headless-shell/chrome-headless-shell"),
	};
	assert_eq!(
		browser_roots(&opt),
		vec![(
			PathBuf::from("/opt/chrome-headless-shell/chrome-headless-shell"),
			PathBuf::from("/opt/chrome-headless-shell/chrome-headless-shell")
		)]
	);
	Ok(())
}

#[test]
fn require_success_maps_sandbox_outcomes_to_screenshot_errors() -> Result<()> {
	let ok = SandboxOutcome {
		stdout: Vec::new(),
		stderr: Vec::new(),
		stdout_truncated: false,
		stderr_truncated: false,
		timed_out: false,
		exit_code: Some(0),
	};
	assert!(require_success(&ok).is_ok());

	let failed = SandboxOutcome {
		exit_code: Some(3),
		..ok.clone()
	};
	let err = require_success(&failed);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("failed"), "{message}"),
		_ => return Err(Error::Chat("expected a failed-browser error".to_string())),
	}

	let killed = SandboxOutcome {
		exit_code: None,
		..ok.clone()
	};
	let err = require_success(&killed);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("failed"), "{message}"),
		_ => return Err(Error::Chat("expected a failed-browser error".to_string())),
	}

	let timed = SandboxOutcome {
		timed_out: true,
		..ok
	};
	let err = require_success(&timed);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("timed out"), "{message}"),
		_ => return Err(Error::Chat("expected a timeout error".to_string())),
	}
	Ok(())
}

#[test]
fn capture_page_url_percent_encodes_the_page_name() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-url")?;
	write_test_file(&dir.path_str(), "site/my page.html", b"<h1>hello</h1>")?;
	let root = filesystem::safe_path(&dir.path_str(), "site")?;
	let page = RelativePath::try_new("my page.html")?;
	let server = preview::CaptureServer::start(&root, &page)?;
	assert!(server.page_url().starts_with("http://127.0.0.1:"));
	assert!(server.page_url().ends_with("/my%20page.html"));
	Ok(())
}

#[test]
fn read_screenshot_returns_the_png() -> Result<()> {
	let temp = TempDir::create()?;
	let output = format!("{}/screenshot.png", temp.base);
	fs::write(&output, png()?)?;
	let shot = read_screenshot(&temp)?;
	assert_eq!(shot.png, png()?);
	Ok(())
}

#[test]
fn read_screenshot_rejects_missing_or_non_png_output() -> Result<()> {
	let temp = TempDir::create()?;

	let err = read_screenshot(&temp);
	match err {
		Err(Error::Chat(message)) => {
			assert!(message.contains("did not produce a screenshot"), "{message}");
		},
		_ => return Err(Error::Chat("expected a missing-output error".to_string())),
	}

	let output = format!("{}/screenshot.png", temp.base);
	fs::write(&output, "plain text")?;
	let err = read_screenshot(&temp);
	match err {
		Err(Error::Chat(message)) => {
			assert!(message.contains("did not produce a PNG"), "{message}")
		},
		_ => return Err(Error::Chat("expected an invalid-output error".to_string())),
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
fn chrome_canary_cannot_load_a_file_outside_the_workspace() -> Result<()> {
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
	let root = SafePath::new(&workspace.to_string_lossy())?;
	let shot = capture_with(
		&browser,
		&page,
		&root,
		ScreenshotWidth::try_new(200)?,
		ScreenshotHeight::try_new(200)?,
	)?;
	let pixel = pixel_at(&shot.png, 50, 50)?;
	// Inside the bubblewrap sandbox the outside file does not exist: only
	// the workspace (read-only) and the scratch dir are mounted, and the
	// capture server only serves that workspace. The test fails loudly if
	// the sandbox ever starts leaking outside files again.
	assert_ne!(
		pixel,
		[255, 0, 0],
		"a file:// image outside the workspace loaded inside the sandbox"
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
	let root = SafePath::new(&workspace.to_string_lossy())?;
	let result = capture_with(
		&browser,
		&page,
		&root,
		ScreenshotWidth::try_new(200)?,
		ScreenshotHeight::try_new(200)?,
	);
	thread::sleep(Duration::from_millis(100));
	stop.store(true, Ordering::SeqCst);
	let _ = server.join();
	result?;

	// The capture server serves only its own workspace under the preview CSP,
	// and the dead proxy and resolver rules block every other endpoint: no
	// request can reach a loopback HTTP endpoint.
	assert_eq!(
		hits.load(Ordering::SeqCst),
		0,
		"a loopback HTTP endpoint was reached from inside the sandbox"
	);
	Ok(())
}

/// Whether the test runner can reach Google Fonts over HTTPS. The font
/// canary below skips when it cannot, so offline machines stay green.
fn google_fonts_reachable() -> bool {
	let Ok(addrs) = "fonts.googleapis.com:443".to_socket_addrs() else {
		return false;
	};
	addrs.into_iter().any(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok())
}

#[test]
fn chrome_canary_loads_google_fonts_stylesheet() -> Result<()> {
	let Some(browser) = canary_browser() else {
		return Ok(());
	};
	if !google_fonts_reachable() {
		eprintln!("skipping Google Fonts canary: fonts.googleapis.com is unreachable");
		return Ok(());
	}
	let dir = TestDir::named("frammy-screenshot-canary-fonts")?;
	let workspace = dir.child("workspace")?;
	let page_path = workspace.join("index.html");
	fs::write(
		&page_path,
		"<!doctype html><style>body{margin:0;height:100vh}</style>\
		 <link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Roboto&display=block\" \
		 onload=\"document.body.style.background='#00ff00'\" \
		 onerror=\"document.body.style.background='#ff0000'\">",
	)?;
	let page = SafePath::new(&page_path.to_string_lossy())?;
	let root = SafePath::new(&workspace.to_string_lossy())?;
	let shot = capture_with(
		&browser,
		&page,
		&root,
		ScreenshotWidth::try_new(200)?,
		ScreenshotHeight::try_new(200)?,
	)?;
	let pixel = pixel_at(&shot.png, 100, 100)?;
	assert!(
		pixel[1] > 200 && pixel[0] < 50 && pixel[2] < 50,
		"the preview-allowed Google Fonts stylesheet did not load: {pixel:?}"
	);
	Ok(())
}
