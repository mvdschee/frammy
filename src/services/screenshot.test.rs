use super::*;
use crate::{Error, Result, utils::TestDir};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use std::{collections::HashMap, os::unix::fs::PermissionsExt};

/// A real 1x1 transparent PNG so the image sniffer recognises the bytes.
const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn png() -> Result<Vec<u8>> {
	BASE64.decode(PNG_B64).map_err(|_| Error::Config("invalid test PNG fixture".to_string()))
}

fn no_standard_paths(_engine: Engine) -> &'static [&'static str] {
	&[]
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
prev=""
for arg in "$@"; do
  case "$arg" in
    --screenshot=*) out="${{arg#--screenshot=}}" ;;
  esac
  if [ "$prev" = "--screenshot-path" ]; then out="$arg"; fi
  prev="$arg"
done
cp "{}" "$out"
"#,
		fixture.display()
	);
	write_script(dir, "fake-browser", &body)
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
fn discover_honors_env_overrides() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-discovery")?;
	let ladybird = dir.path().join("ladybird");
	fs::write(&ladybird, "")?;
	let chrome = dir.path().join("chrome-headless-shell");
	fs::write(&chrome, "")?;

	// SCREENSHOT_BIN infers the engine from the binary name
	let env: HashMap<&str, String> =
		HashMap::from([("SCREENSHOT_BIN", ladybird.to_string_lossy().to_string())]);
	let browser = discover_with(&|key| env.get(key).cloned(), None, &no_standard_paths)?;
	assert_eq!(browser.engine, Engine::Ladybird);
	assert_eq!(browser.binary, ladybird);

	let env: HashMap<&str, String> =
		HashMap::from([("SCREENSHOT_BIN", chrome.to_string_lossy().to_string())]);
	let browser = discover_with(&|key| env.get(key).cloned(), None, &no_standard_paths)?;
	assert_eq!(browser.engine, Engine::ChromeHeadlessShell);
	assert_eq!(browser.binary, chrome);

	// per-engine overrides pick the engine explicitly
	let env: HashMap<&str, String> =
		HashMap::from([("LADYBIRD_BIN", ladybird.to_string_lossy().to_string())]);
	let browser = discover_with(&|key| env.get(key).cloned(), None, &no_standard_paths)?;
	assert_eq!(browser.engine, Engine::Ladybird);
	assert_eq!(browser.binary, ladybird);

	let env: HashMap<&str, String> =
		HashMap::from([("CHROME_HEADLESS_SHELL_BIN", ladybird.to_string_lossy().to_string())]);
	let browser = discover_with(&|key| env.get(key).cloned(), None, &no_standard_paths)?;
	assert_eq!(browser.engine, Engine::ChromeHeadlessShell);

	// a PATH hit supplies the primary engine
	let browser = discover_with(&|_| None, Some(dir.path_str().as_ref()), &no_standard_paths)?;
	assert_eq!(browser.engine, Engine::ChromeHeadlessShell);
	assert_eq!(browser.binary, chrome);

	// an override pointing at a missing file is a clear tool error
	let env: HashMap<&str, String> = HashMap::from([(
		"SCREENSHOT_BIN",
		dir.path().join("missing").to_string_lossy().to_string(),
	)]);
	let err = discover_with(&|key| env.get(key).cloned(), None, &no_standard_paths);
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
	let err = discover_with(&|_| None, Some(""), &no_standard_paths);
	match err {
		Err(Error::Chat(message)) => assert!(message.contains("no browser available")),
		_ => return Err(Error::Chat("expected a no-browser error".to_string())),
	}
	Ok(())
}

#[test]
fn find_binary_searches_path_then_standard_paths() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-find")?;
	let ladybird = dir.path().join("ladybird");
	fs::write(&ladybird, "")?;

	let from_path = find_binary(Engine::Ladybird, Some(dir.path_str().as_ref()), &[]);
	assert_eq!(from_path, Some(ladybird));

	let standard_dir = dir.child("usr-local-bin")?;
	let chrome = standard_dir.join("chrome-headless-shell");
	fs::write(&chrome, "")?;
	let standard = chrome.to_string_lossy().to_string();
	let from_standard = find_binary(Engine::ChromeHeadlessShell, Some(""), &[standard.as_str()]);
	assert_eq!(from_standard, Some(chrome));

	let missing = find_binary(Engine::ChromeHeadlessShell, Some(""), &[]);
	assert_eq!(missing, None);
	Ok(())
}

#[test]
fn browser_command_uses_engine_specific_flags() -> Result<()> {
	let output = SafePath::new("/tmp/render-test/screenshot.png")?;
	let profile = SafePath::new("/tmp/render-test/profile")?;
	let width = ScreenshotWidth::try_new(640)?;
	let height = ScreenshotHeight::try_new(480)?;
	let binary = Path::new("/bin/true");

	let chrome = browser_command(
		Engine::ChromeHeadlessShell,
		binary,
		"file:///tmp/index.html",
		&output,
		&profile,
		width,
		height,
	);
	let args: Vec<String> =
		chrome.get_args().map(|arg| arg.to_string_lossy().to_string()).collect();
	assert!(args.contains(&"--screenshot=/tmp/render-test/screenshot.png".to_string()));
	assert!(args.contains(&"--window-size=640,480".to_string()));
	assert!(args.contains(&"--hide-scrollbars".to_string()));
	assert!(args.contains(&"--user-data-dir=/tmp/render-test/profile".to_string()));
	// untrusted model-written pages stay offline: no DNS, all HTTP(S) through
	// a dead proxy (loopback included)
	assert!(args.contains(&"--host-resolver-rules=MAP * ~NOTFOUND".to_string()));
	assert!(args.contains(&"--proxy-server=http://127.0.0.1:9".to_string()));
	assert!(args.contains(&"--proxy-bypass-list=<-loopback>".to_string()));
	assert_eq!(args.last().map(String::as_str), Some("file:///tmp/index.html"));

	let ladybird = browser_command(
		Engine::Ladybird,
		binary,
		"file:///tmp/index.html",
		&output,
		&profile,
		width,
		height,
	);
	let args: Vec<String> =
		ladybird.get_args().map(|arg| arg.to_string_lossy().to_string()).collect();
	assert!(args.contains(&"--headless=screenshot".to_string()));
	assert!(args.contains(&"--temporary-profile".to_string()));
	assert!(args.windows(2).any(|pair| {
		pair[0] == "--screenshot-path" && pair[1] == "/tmp/render-test/screenshot.png"
	}));
	assert!(args.windows(2).any(|pair| pair[0] == "--window-width" && pair[1] == "640"));
	assert!(args.windows(2).any(|pair| pair[0] == "--window-height" && pair[1] == "480"));
	assert_eq!(args.last().map(String::as_str), Some("file:///tmp/index.html"));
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
fn capture_reads_the_png_for_both_engines() -> Result<()> {
	let dir = TestDir::named("frammy-screenshot-capture")?;
	let fixture = dir.path().join("fixture.png");
	fs::write(&fixture, png()?)?;
	let script = fake_browser_script(&dir, &fixture)?;
	let page = screenshot_page(&dir)?;
	let width = ScreenshotWidth::try_new(320)?;
	let height = ScreenshotHeight::try_new(200)?;

	for engine in [Engine::ChromeHeadlessShell, Engine::Ladybird] {
		let browser = Browser {
			engine,
			binary: script.clone(),
		};
		let shot = capture_with(&browser, &page, width, height)?;
		assert_eq!(shot.png, png()?);
	}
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
		engine: Engine::ChromeHeadlessShell,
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
		engine: Engine::ChromeHeadlessShell,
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
		engine: Engine::ChromeHeadlessShell,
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
fn temp_dir_is_removed_on_drop() -> Result<()> {
	let temp = TempDir::create()?;
	let path = std::path::PathBuf::from(&temp.base);
	assert!(path.is_dir());
	assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o700);
	drop(temp);
	assert!(!path.exists());
	Ok(())
}
