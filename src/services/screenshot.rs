//! Headless-browser screenshots for the `render_preview` tool. The primary
//! engine is `chrome-headless-shell` (Blink, the same engine as the preview
//! iframe); Ladybird is the independent fallback. Both run as a one-shot CLI
//! over a local `file://` page, with a viewport, a timeout and a byte cap.

use crate::{
	Error, Result,
	core::{
		handlers::filesystem::ConfinedDir,
		models::{
			chat::conversations::MediaType,
			filesystem::{RelativePath, SafePath},
		},
	},
	newtype,
	services::image_processing,
};
use std::{
	env, fs,
	path::{Path, PathBuf},
	process::{Command, ExitStatus, Stdio},
	thread,
	time::{Duration, Instant},
};
use url::Url;
use uuid::Uuid;

/// Default viewport for `render_preview`, matching the spike measurements.
pub const DEFAULT_WIDTH: u32 = 1280;
pub const DEFAULT_HEIGHT: u32 = 800;
/// Largest viewport side, so one screenshot cannot exhaust memory.
const MAX_DIMENSION: u32 = 2560;
/// Longest one screenshot may run before the browser process is killed.
const TIMEOUT: Duration = Duration::from_secs(30);
/// Cap on the PNG bytes handed to the model, same as `view_image`.
const MAX_PNG_BYTES: u64 = 5 * 1024 * 1024;

// --- Viewport ---

newtype!(
	/// Viewport width for `render_preview`, bounded by `MAX_DIMENSION`.
	/// Construction is the validation.
	ScreenshotWidth(u32),
	derive(Copy, Eq)
);

impl ScreenshotWidth {
	pub fn try_new(value: u32) -> Result<Self> {
		validate_dimension("width", value)?;
		Ok(Self(value))
	}

	pub const fn value(self) -> u32 {
		self.0
	}
}

newtype!(
	/// Viewport height for `render_preview`, bounded by `MAX_DIMENSION`.
	/// Construction is the validation.
	ScreenshotHeight(u32),
	derive(Copy, Eq)
);

impl ScreenshotHeight {
	pub fn try_new(value: u32) -> Result<Self> {
		validate_dimension("height", value)?;
		Ok(Self(value))
	}

	pub const fn value(self) -> u32 {
		self.0
	}
}

fn validate_dimension(label: &str, value: u32) -> Result<()> {
	if value == 0 {
		return Err(Error::Chat(format!("screenshot {label} must be greater than zero")));
	}
	if value > MAX_DIMENSION {
		return Err(Error::Chat(format!("screenshot {label} too large (max {MAX_DIMENSION})")));
	}
	Ok(())
}

/// One rendered page as PNG bytes.
pub struct Screenshot {
	pub png: Vec<u8>,
}

// --- Capture ---

/// Renders `page` (an existing regular file inside a confined workspace) at
/// the requested viewport and returns the PNG. Fails with a clear
/// "no browser available" error when neither engine is installed.
pub fn capture(
	page: &SafePath,
	width: ScreenshotWidth,
	height: ScreenshotHeight,
) -> Result<Screenshot> {
	let browser = discover()?;
	capture_with(&browser, page, width, height)
}

fn capture_with(
	browser: &Browser,
	page: &SafePath,
	width: ScreenshotWidth,
	height: ScreenshotHeight,
) -> Result<Screenshot> {
	let page_url = file_url(page)?;
	let temp = TempDir::create()?;
	let profile = SafePath::new(&temp.absolute("profile"))
		.map_err(|e| Error::Chat(format!("screenshot profile path: {e}")))?;
	let output = SafePath::new(&temp.absolute("screenshot.png"))
		.map_err(|e| Error::Chat(format!("screenshot output path: {e}")))?;
	let output_name = RelativePath::try_new("screenshot.png")?;

	let mut command = browser_command(
		browser.engine,
		&browser.binary,
		&page_url,
		&output,
		&profile,
		width,
		height,
	);
	let status = run_with_timeout(&mut command, TIMEOUT)?;
	if !status.success() {
		return Err(Error::Chat(format!("screenshot browser failed ({status})")));
	}

	if !temp.dir.exists(&output_name).map_err(|e| Error::Chat(format!("screenshot output: {e}")))? {
		return Err(Error::Chat("screenshot browser did not produce a screenshot".to_string()));
	}
	let png = temp
		.dir
		.read_bounded(&output_name, MAX_PNG_BYTES)
		.map_err(|e| Error::Chat(format!("screenshot output: {e}")))?;
	if image_processing::sniff(&png) != Some(MediaType::Png) {
		return Err(Error::Chat("screenshot browser did not produce a PNG".to_string()));
	}

	Ok(Screenshot {
		png,
	})
}

/// The `file://` URL for a page. `DATA_DIR` is always resolved to an absolute
/// path by config, and the page was verified through its confined workspace
/// handle before this call; the URL constructor percent-encodes spaces and
/// reserved characters.
fn file_url(page: &SafePath) -> Result<String> {
	if !page.as_str().starts_with('/') {
		return Err(Error::Chat("preview page path must be absolute".to_string()));
	}
	Url::from_file_path(page.as_str())
		.map(|url| url.to_string())
		.map_err(|_| Error::Chat("cannot build a file URL for the preview page".to_string()))
}

/// A unique scratch directory for one screenshot (output file and the
/// browser's throwaway profile), created `0700` through a confined handle
/// and removed when the capture returns.
struct TempDir {
	parent: ConfinedDir,
	name: RelativePath,
	dir: ConfinedDir,
	base: String,
}

impl TempDir {
	fn create() -> Result<Self> {
		let temp_root = env::temp_dir();
		let temp_root = if temp_root.is_absolute() {
			temp_root
		} else {
			let cwd = env::current_dir()
				.map_err(|e| Error::Chat(format!("cannot resolve the screenshot temp dir: {e}")))?;
			cwd.join(temp_root)
		};
		let root_str = temp_root
			.to_str()
			.ok_or_else(|| Error::Chat("screenshot temp dir is not valid UTF-8".to_string()))?;
		let root_safe = SafePath::new(root_str)
			.map_err(|e| Error::Chat(format!("screenshot temp dir: {e}")))?;
		let parent = ConfinedDir::open_trusted(&root_safe)
			.map_err(|e| Error::Chat(format!("cannot open the screenshot temp root: {e}")))?;
		let name_str = format!("frammy-render-{}", Uuid::new_v4());
		let name = RelativePath::try_new(&name_str)
			.map_err(|e| Error::Chat(format!("screenshot temp dir: {e}")))?;
		parent
			.create_dir_all(&name)
			.map_err(|e| Error::Chat(format!("cannot create the screenshot temp dir: {e}")))?;
		let dir = parent
			.open_dir(&name)
			.map_err(|e| Error::Chat(format!("cannot open the screenshot temp dir: {e}")))?;
		let base = format!("{}/{name_str}", root_safe.as_str().trim_end_matches('/'));
		Ok(Self {
			parent,
			name,
			dir,
			base,
		})
	}

	fn absolute(&self, child: &str) -> String {
		format!("{}/{child}", self.base)
	}
}

impl Drop for TempDir {
	fn drop(&mut self) {
		let _ = self.parent.remove_dir_all(&self.name);
	}
}

// --- Engines and discovery ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
	ChromeHeadlessShell,
	Ladybird,
}

#[derive(Clone, Debug)]
struct Browser {
	engine: Engine,
	binary: PathBuf,
}

/// Discovery order: explicit env override, then the primary engine on PATH and
/// standard install paths, then the Ladybird fallback the same way.
fn discover() -> Result<Browser> {
	let path_var = env::var("PATH").ok();
	discover_with(&|key| env::var(key).ok(), path_var.as_deref(), &standard_paths)
}

fn discover_with(
	env_value: &dyn Fn(&str) -> Option<String>,
	path_var: Option<&str>,
	standard: &dyn Fn(Engine) -> &'static [&'static str],
) -> Result<Browser> {
	if let Some(value) = env_value("SCREENSHOT_BIN") {
		// foxguard: ignore[rs/no-path-traversal]
		// explicit operator override: the binary path is the setting itself
		let binary = PathBuf::from(value);
		let engine = engine_for_path(&binary);
		return explicit_binary("SCREENSHOT_BIN", binary, engine);
	}
	if let Some(value) = env_value("CHROME_HEADLESS_SHELL_BIN") {
		// foxguard: ignore[rs/no-path-traversal]
		// explicit operator override: the binary path is the setting itself
		let binary = PathBuf::from(value);
		return explicit_binary("CHROME_HEADLESS_SHELL_BIN", binary, Engine::ChromeHeadlessShell);
	}
	if let Some(value) = env_value("LADYBIRD_BIN") {
		// foxguard: ignore[rs/no-path-traversal]
		// explicit operator override: the binary path is the setting itself
		let binary = PathBuf::from(value);
		return explicit_binary("LADYBIRD_BIN", binary, Engine::Ladybird);
	}

	for engine in [Engine::ChromeHeadlessShell, Engine::Ladybird] {
		if let Some(binary) = find_binary(engine, path_var, standard(engine)) {
			return Ok(Browser {
				engine,
				binary,
			});
		}
	}

	Err(Error::Chat(
		"no browser available for render_preview: install chrome-headless-shell or Ladybird, or \
		 set SCREENSHOT_BIN, CHROME_HEADLESS_SHELL_BIN or LADYBIRD_BIN"
			.to_string(),
	))
}

fn explicit_binary(var: &str, binary: PathBuf, engine: Engine) -> Result<Browser> {
	if !binary.is_file() {
		return Err(Error::Chat(format!("{var} does not point to an existing file")));
	}
	Ok(Browser {
		engine,
		binary,
	})
}

/// A bare `SCREENSHOT_BIN` override does not carry an engine variant, so the
/// file name picks the flag set: a `ladybird` binary runs the Ladybird
/// command, anything else the chrome-headless-shell command.
fn engine_for_path(binary: &Path) -> Engine {
	let name = binary.file_name().and_then(|name| name.to_str()).unwrap_or("").to_ascii_lowercase();
	if name.contains("ladybird") {
		Engine::Ladybird
	} else {
		Engine::ChromeHeadlessShell
	}
}

fn find_binary(engine: Engine, path_var: Option<&str>, standard: &[&str]) -> Option<PathBuf> {
	let names: &[&str] = match engine {
		Engine::ChromeHeadlessShell => &["chrome-headless-shell"],
		Engine::Ladybird => &["ladybird", "Ladybird"],
	};
	if let Some(path_var) = path_var {
		for dir in env::split_paths(path_var) {
			for name in names {
				let candidate = dir.join(name);
				if candidate.is_file() {
					return Some(candidate);
				}
			}
		}
	}
	for candidate in standard {
		// foxguard: ignore[rs/no-path-traversal]
		// candidate comes from the compile-time standard path table
		let path = PathBuf::from(candidate);
		if path.is_file() {
			return Some(path);
		}
	}
	None
}

fn standard_paths(engine: Engine) -> &'static [&'static str] {
	match engine {
		Engine::ChromeHeadlessShell => &[
			"/usr/local/bin/chrome-headless-shell",
			"/usr/bin/chrome-headless-shell",
			"/opt/chrome-headless-shell/chrome-headless-shell",
			"/opt/homebrew/bin/chrome-headless-shell",
		],
		Engine::Ladybird => &[
			"/Applications/Ladybird.app/Contents/MacOS/Ladybird",
			"/Applications/Ladybird.app/Contents/MacOS/Hub",
			"/usr/local/bin/ladybird",
			"/usr/bin/ladybird",
			"/opt/ladybird/ladybird",
		],
	}
}

// --- Command ---

fn browser_command(
	engine: Engine,
	binary: &Path,
	page_url: &str,
	output: &SafePath,
	profile: &SafePath,
	width: ScreenshotWidth,
	height: ScreenshotHeight,
) -> Command {
	// foxguard: ignore[rs/no-command-injection]
	// the binary comes from discovery (env/PATH/standard paths) and every
	// argument goes through .arg — no shell
	let mut command = Command::new(binary);
	match engine {
		Engine::ChromeHeadlessShell => {
			command
				.arg(format!("--screenshot={}", output.as_str()))
				.arg(format!("--window-size={},{}", width.value(), height.value()))
				.arg("--hide-scrollbars")
				.arg(format!("--user-data-dir={}", profile.as_str()))
				// The page is model-written and untrusted: no DNS, no proxy-free
				// HTTP(S) (loopback included), no background services. All
				// requests go to a dead proxy, so even raw-IP targets cannot be
				// reached; the file:// page itself needs no network.
				.arg("--host-resolver-rules=MAP * ~NOTFOUND")
				.arg("--proxy-server=http://127.0.0.1:9")
				.arg("--proxy-bypass-list=<-loopback>")
				.arg("--disable-background-networking")
				.arg("--disable-component-update")
				.arg("--disable-default-apps")
				.arg("--disable-extensions")
				.arg("--disable-sync")
				.arg("--disable-translate")
				.arg("--no-first-run");
			if running_as_root() {
				// the container runs as root: Chromium refuses its sandbox
				// there, and Docker's 64 MB /dev/shm is small for a page
				command.arg("--no-sandbox").arg("--disable-dev-shm-usage");
			}
		},
		Engine::Ladybird => {
			command
				.arg("--headless=screenshot")
				.arg("--screenshot-path")
				.arg(output.as_str())
				.arg("--window-width")
				.arg(width.value().to_string())
				.arg("--window-height")
				.arg(height.value().to_string())
				.arg("--temporary-profile");
		},
	}
	command.arg(page_url);
	command
}

/// True when the effective uid is 0 (the container default). Reads the fixed
/// procfs path `/proc/self/status` so no unsafe uid call is needed; non-Linux
/// hosts and unreadable procfs answer false. Phase 7 removes this root branch.
fn running_as_root() -> bool {
	fs::read_to_string("/proc/self/status")
		.ok()
		.and_then(|status| {
			status.lines().find_map(|line| {
				let rest = line.strip_prefix("Uid:")?;
				let effective = rest.split_whitespace().nth(1)?;
				Some(effective.parse::<u32>().ok()? == 0)
			})
		})
		.unwrap_or(false)
}

fn run_with_timeout(command: &mut Command, timeout: Duration) -> Result<ExitStatus> {
	let mut child = command
		.stdin(Stdio::null())
		.stdout(Stdio::null())
		.stderr(Stdio::null())
		.spawn()
		.map_err(|e| Error::Chat(format!("cannot start the screenshot browser: {e}")))?;

	let started = Instant::now();
	loop {
		match child.try_wait() {
			Ok(Some(status)) => return Ok(status),
			Ok(None) if started.elapsed() >= timeout => {
				let _ = child.kill();
				let _ = child.wait();
				return Err(Error::Chat(format!(
					"screenshot timed out after {}s",
					timeout.as_secs()
				)));
			},
			Ok(None) => thread::sleep(Duration::from_millis(20)),
			Err(e) => {
				let _ = child.kill();
				let _ = child.wait();
				return Err(Error::Chat(format!("cannot wait for the screenshot browser: {e}")));
			},
		}
	}
}

#[cfg(test)]
#[path = "screenshot.test.rs"]
mod test;
