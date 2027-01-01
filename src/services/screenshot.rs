//! Headless-browser screenshots for the `render_preview` tool and artifact
//! card thumbnails, using `chrome-headless-shell` (Blink, the same engine as
//! the preview iframe). The browser runs as a one-shot CLI inside the
//! [`crate::services::sandbox`] bubblewrap sandbox (only the page's workspace
//! read-only and a scratch directory writable) with a viewport, a timeout and
//! a byte cap. For one capture a loopback server serves the workspace under
//! [`crate::services::preview::PREVIEW_CSP`] — the same policy as the live
//! preview — so pages load webfonts and nothing else external.

use crate::{
	Error, Result,
	core::{
		handlers::filesystem::{self, ConfinedDir},
		models::{
			chat::conversations::MediaType,
			filesystem::{RelativePath, SafePath},
		},
	},
	newtype,
	services::{
		image_processing,
		limits::BlockingGate,
		preview,
		sandbox::{self, SandboxOutcome, SandboxRoots, SandboxSpec},
	},
};
use std::{
	env,
	path::{Path, PathBuf},
	process::Command,
	sync::{Arc, OnceLock},
	time::Duration,
};
use uuid::Uuid;

/// Default viewport for `render_preview`, matching the spike measurements.
pub const DEFAULT_WIDTH: u32 = 1280;
pub const DEFAULT_HEIGHT: u32 = 800;
/// Largest viewport side, so one screenshot cannot exhaust memory.
const MAX_DIMENSION: u32 = 2560;
/// Longest one screenshot may run before the browser process is killed.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Concurrent headless-browser captures allowed across the process.
const MAX_CONCURRENT_CAPTURES: usize = 2;
static CAPTURE_GATE: OnceLock<Arc<BlockingGate>> = OnceLock::new();

fn capture_gate() -> &'static Arc<BlockingGate> {
	CAPTURE_GATE.get_or_init(|| BlockingGate::new(MAX_CONCURRENT_CAPTURES))
}
/// Cap on the PNG bytes handed to the model, same as `view_image`.
const MAX_PNG_BYTES: u64 = 5 * 1024 * 1024;
/// Standard install locations checked after `PATH`.
const CHROME_STANDARD_PATHS: &[&str] = &[
	"/usr/local/bin/chrome-headless-shell",
	"/usr/bin/chrome-headless-shell",
	"/opt/chrome-headless-shell/chrome-headless-shell",
	"/usr/bin/chromium-headless-shell",
	"/opt/homebrew/bin/chrome-headless-shell",
];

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

/// Renders `page` (an existing regular file inside the confined workspace
/// `root`) at the requested viewport and returns the PNG. Fails with a clear
/// "no browser available" error when `chrome-headless-shell` is not
/// installed, or "no sandbox available" when bubblewrap is missing.
pub fn capture(
	page: &SafePath,
	root: &SafePath,
	width: ScreenshotWidth,
	height: ScreenshotHeight,
) -> Result<Screenshot> {
	let browser = discover()?;
	let _permit = capture_gate().acquire();
	capture_with(&browser, page, root, width, height)
}

fn capture_with(
	browser: &Browser,
	page: &SafePath,
	root: &SafePath,
	width: ScreenshotWidth,
	height: ScreenshotHeight,
) -> Result<Screenshot> {
	let page_relative = filesystem::relative_to(root, page)
		.map_err(|_| Error::Chat("preview page must be inside the workspace".to_string()))?;
	let server = preview::CaptureServer::start(root, &page_relative)?;
	let page_url = server.page_url().to_string();
	let temp = TempDir::create()?;
	let profile = SafePath::new(&temp.absolute("profile"))
		.map_err(|e| Error::Chat(format!("screenshot profile path: {e}")))?;
	let output = SafePath::new(&temp.absolute("screenshot.png"))
		.map_err(|e| Error::Chat(format!("screenshot output path: {e}")))?;

	// foxguard: ignore[rs/no-path-traversal]
	// the workspace is a validated SafePath and the temp directory a fresh
	// UUID dir under the process temp dir; both bind at their real paths
	// because the sandboxed Chrome reads the workspace at that path
	let readonly = vec![(PathBuf::from(root.as_str()), PathBuf::from(root.as_str()))];
	let spec = SandboxSpec {
		roots: SandboxRoots::new(
			vec![(PathBuf::from(temp.base.as_str()), PathBuf::from(temp.base.as_str()))],
			[readonly, browser_roots(browser)].concat(),
		)?,
		// Network is shared so Chrome can reach the one-shot loopback capture
		// server and the two Google Fonts hosts the preview CSP allows; the
		// resolver and proxy flags below are the second layer.
		network: true,
		// foxguard: ignore[rs/no-path-traversal]
		// the temp directory is a fresh UUID dir under the process temp dir
		chdir: PathBuf::from(temp.base.as_str()),
		disable_userns: false,
	};
	let argv = browser_command(
		&browser.binary,
		&page_url,
		&output,
		&profile,
		width,
		height,
		&server.bypass_host(),
	);
	let outcome = sandbox::run(spec, argv, TIMEOUT);
	drop(server);
	require_success(&outcome?)?;
	read_screenshot(&temp)
}

/// The browser binary as its own read-only bind when it is not under a
/// system directory the sandbox already exposes (e.g. an `/opt` install).
fn browser_roots(browser: &Browser) -> Vec<(PathBuf, PathBuf)> {
	if browser.binary.starts_with("/usr") {
		return Vec::new();
	}
	let binary = browser.binary.clone();
	vec![(binary.clone(), binary)]
}

/// Maps the sandbox outcome to the screenshot's success or failure text.
fn require_success(outcome: &SandboxOutcome) -> Result<()> {
	if outcome.timed_out {
		return Err(Error::Chat(format!("screenshot timed out after {}s", TIMEOUT.as_secs())));
	}
	if outcome.exit_code != Some(0) {
		return Err(Error::Chat(format!(
			"screenshot browser failed (exit code {})",
			outcome.exit_code.map(|code| code.to_string()).unwrap_or_else(|| "unknown".to_string())
		)));
	}
	Ok(())
}

/// Verifies the browser produced a PNG and reads it back, byte-capped.
fn read_screenshot(temp: &TempDir) -> Result<Screenshot> {
	let output_name = RelativePath::try_new("screenshot.png")?;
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

// --- Discovery ---

#[derive(Clone, Debug)]
struct Browser {
	binary: PathBuf,
}

/// Discovery order: explicit env override, then `chrome-headless-shell` on
/// `PATH` and standard install paths.
fn discover() -> Result<Browser> {
	let path_var = env::var("PATH").ok();
	discover_with(&|key| env::var(key).ok(), path_var.as_deref(), CHROME_STANDARD_PATHS)
}

fn discover_with(
	env_value: &dyn Fn(&str) -> Option<String>,
	path_var: Option<&str>,
	standard: &[&str],
) -> Result<Browser> {
	if let Some(value) = env_value("SCREENSHOT_BIN") {
		// foxguard: ignore[rs/no-path-traversal]
		// explicit operator override: the binary path is the setting itself
		return explicit_binary("SCREENSHOT_BIN", PathBuf::from(value));
	}
	if let Some(value) = env_value("CHROME_HEADLESS_SHELL_BIN") {
		// foxguard: ignore[rs/no-path-traversal]
		// explicit operator override: the binary path is the setting itself
		return explicit_binary("CHROME_HEADLESS_SHELL_BIN", PathBuf::from(value));
	}
	if let Some(binary) = find_binary(path_var, standard) {
		return Ok(Browser {
			binary,
		});
	}

	Err(Error::Chat(
		"no browser available for render_preview: install chrome-headless-shell or set \
		 SCREENSHOT_BIN or CHROME_HEADLESS_SHELL_BIN"
			.to_string(),
	))
}

fn explicit_binary(var: &str, binary: PathBuf) -> Result<Browser> {
	if !binary.is_file() {
		return Err(Error::Chat(format!("{var} does not point to an existing file")));
	}
	Ok(Browser {
		binary,
	})
}

fn find_binary(path_var: Option<&str>, standard: &[&str]) -> Option<PathBuf> {
	if let Some(path_var) = path_var {
		for dir in env::split_paths(path_var) {
			let candidate = dir.join("chrome-headless-shell");
			if candidate.is_file() {
				return Some(candidate);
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

// --- Command ---

/// The Chrome arguments for one screenshot, executed by the sandbox runner.
/// The second-layer network containment allows only the one-shot loopback
/// capture server and the two Google Fonts hosts the preview CSP permits:
/// everything else has no DNS (`~NOTFOUND`, apart from the two font hosts and
/// the capture server's numeric `127.0.0.1` host, which Chrome resolves even
/// for the exempted loopback port) and every other HTTP(S) request — loopback
/// included — goes to a dead proxy. The capture server's own responses carry
/// the preview CSP, which is the first layer (`connect-src 'none'`,
/// `default-src 'none'`, only the font origins allowed). All Chrome flags stay
/// as the second layer inside the namespace.
fn browser_command(
	binary: &Path,
	page_url: &str,
	output: &SafePath,
	profile: &SafePath,
	width: ScreenshotWidth,
	height: ScreenshotHeight,
	capture_server: &str,
) -> Vec<String> {
	vec![
		// foxguard: ignore[rs/no-command-injection]
		// the binary comes from discovery (env/PATH/standard paths) and the
		// list goes to the sandbox runner's Command.args — no shell
		binary.to_string_lossy().into_owned(),
		format!("--screenshot={}", output.as_str()),
		format!("--window-size={},{}", width.value(), height.value()),
		"--hide-scrollbars".to_string(),
		format!("--user-data-dir={}", profile.as_str()),
		"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE fonts.googleapis.com, EXCLUDE \
		 fonts.gstatic.com, EXCLUDE 127.0.0.1"
			.to_string(),
		"--proxy-server=http://127.0.0.1:9".to_string(),
		format!(
			"--proxy-bypass-list=<-loopback>;{capture_server};fonts.googleapis.com;fonts.gstatic.com"
		),
		"--disable-background-networking".to_string(),
		"--disable-component-update".to_string(),
		"--disable-default-apps".to_string(),
		"--disable-extensions".to_string(),
		"--disable-sync".to_string(),
		"--disable-translate".to_string(),
		// Docker's default /dev/shm is small for a 1280x800 render.
		"--disable-dev-shm-usage".to_string(),
		"--no-first-run".to_string(),
		// Chrome keeps its own sandbox: its renderer sandbox creates user
		// namespaces inside the outer bubblewrap namespace, so Chrome's
		// sandboxing is never disabled.
		page_url.to_string(),
	]
}

#[cfg(test)]
#[path = "screenshot.test.rs"]
mod test;
