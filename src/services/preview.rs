//! Shared preview policy and the loopback server used to render a preview page
//! for a screenshot.
//!
//! The preview routes serve model-written files with [`PREVIEW_CSP`]: only the
//! page's own files plus the Google Fonts stylesheet and font files are
//! reachable, `connect-src` and `form-action` are off. Screenshots
//! (`render_preview` and artifact card thumbnails) render through the same
//! policy: for one capture a small in-process HTTP server on `127.0.0.1`
//! serves the workspace's files with the same header, instead of loading the
//! page from `file://` with no policy at all.

use crate::{
	Error, Result,
	core::{
		handlers::filesystem,
		models::{
			artifact::artifacts::PreviewMediaType,
			filesystem::{RelativePath, SafePath},
		},
	},
};
use std::{
	io::{ErrorKind, Read, Write},
	net::{SocketAddr, TcpListener, TcpStream},
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
	},
	thread::{self, JoinHandle},
	time::Duration,
};
use url::Url;

/// Preview CSP: generated pages run in an opaque sandbox, cannot call the API
/// or reach the network, and are frameable only by our own origin.
/// `style-src 'unsafe-inline'` covers inline `style=""` attributes and
/// `<style>` blocks, and `script-src` allows inline scripts so chat-shared
/// single-file mockups (no external bundle) still run in the sandbox;
/// `connect-src 'none'` keeps every such page off the network. The one network
/// exception is Google Fonts: `style-src` may load their CSS
/// (fonts.googleapis.com) and `font-src` their font files (fonts.gstatic.com),
/// so designs can use webfonts; nothing else external is reachable. The
/// `sandbox` directive mirrors the frontend iframe's sandbox attribute so a
/// direct navigation to the preview URL (not only a framed embed) still runs
/// the model-generated page in an opaque origin.
pub(crate) const PREVIEW_CSP: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; \
	style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
	img-src 'self' data: blob:; font-src 'self' data: blob: https://fonts.gstatic.com; \
	media-src 'self' data: blob:; connect-src 'none'; \
	form-action 'none'; base-uri 'none'; frame-ancestors 'self'; \
	sandbox allow-scripts allow-forms allow-popups";

/// Largest file the capture server serves (the preview route's cap).
const MAX_SERVE_BYTES: u64 = 25 * 1024 * 1024;
/// Longest request head accepted.
const MAX_REQUEST_BYTES: usize = 8 * 1024;
/// Per-socket read/write timeout so one idle browser connection cannot hold
/// the server open past the capture.
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// Accept-loop poll interval; bounds how long dropping a server takes.
const ACCEPT_POLL: Duration = Duration::from_millis(10);

/// One capture's loopback file server. Serves `GET`/`HEAD` for regular files
/// under `root` with the preview CSP and headers, confined the same way the
/// preview route loads files. Dropping it stops the accept loop; the thread
/// outlives the struct only long enough for the poll to observe the stop flag.
pub(crate) struct CaptureServer {
	addr: SocketAddr,
	page_url: String,
	stop: Arc<AtomicBool>,
	thread: Option<JoinHandle<()>>,
}

impl CaptureServer {
	/// Starts the server for `page` (a validated path relative to `root`) and
	/// builds the URL Chrome loads it from.
	pub(crate) fn start(root: &SafePath, page: &RelativePath) -> Result<Self> {
		let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
			.map_err(|e| Error::Chat(format!("cannot start the capture page server: {e}")))?;
		let addr = listener.local_addr().map_err(|e| {
			Error::Chat(format!("cannot read the capture page server address: {e}"))
		})?;
		listener
			.set_nonblocking(true)
			.map_err(|e| Error::Chat(format!("cannot configure the capture page server: {e}")))?;

		let mut url = Url::parse(&format!("http://{addr}/"))
			.map_err(|e| Error::Chat(format!("cannot build the capture page URL: {e}")))?;
		url.path_segments_mut()
			.map_err(|_| Error::Chat("cannot build the capture page URL".to_string()))?
			.pop_if_empty()
			.extend(page.as_str().split('/'));
		let page_url = url.to_string();

		let stop = Arc::new(AtomicBool::new(false));
		let root = root.clone();
		let stop_thread = Arc::clone(&stop);
		let thread = thread::spawn(move || {
			while !stop_thread.load(Ordering::SeqCst) {
				match listener.accept() {
					Ok((stream, _)) => {
						let root = root.clone();
						thread::spawn(move || {
							let _ = handle_connection(stream, &root);
						});
					},
					Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
					Err(_) => break,
				}
			}
		});

		Ok(Self {
			addr,
			page_url,
			stop,
			thread: Some(thread),
		})
	}

	pub(crate) fn page_url(&self) -> &str {
		&self.page_url
	}

	/// The `host:port` exempted from Chrome's dead proxy so the browser can
	/// reach this capture's page (and nothing else on loopback).
	pub(crate) fn bypass_host(&self) -> String {
		self.addr.to_string()
	}
}

impl Drop for CaptureServer {
	fn drop(&mut self) {
		self.stop.store(true, Ordering::SeqCst);
		if let Some(thread) = self.thread.take() {
			let _ = thread.join();
		}
	}
}

fn handle_connection(mut stream: TcpStream, root: &SafePath) -> Result<()> {
	stream
		.set_read_timeout(Some(IO_TIMEOUT))
		.map_err(|e| Error::Chat(format!("capture page connection timeout: {e}")))?;
	stream
		.set_write_timeout(Some(IO_TIMEOUT))
		.map_err(|e| Error::Chat(format!("capture page connection timeout: {e}")))?;

	let Some(head) = read_request_head(&mut stream)? else {
		return Ok(());
	};
	let request_line = head.lines().next().unwrap_or("");
	let mut parts = request_line.split_whitespace();
	let method = parts.next().unwrap_or("");
	let target = parts.next().unwrap_or("");

	match method {
		"GET" | "HEAD" => match load_requested_file(root, target) {
			Some((media_type, bytes)) => {
				write_response(&mut stream, "200 OK", media_type.as_str(), &bytes, method == "GET")
			},
			None => write_response(&mut stream, "404 Not Found", "text/plain", &[], false),
		},
		_ => write_response(&mut stream, "405 Method Not Allowed", "text/plain", &[], false),
	}
}

/// Reads the request head up to the terminating blank line, bounded.
fn read_request_head(stream: &mut TcpStream) -> Result<Option<String>> {
	let mut buf = Vec::with_capacity(1024);
	let mut chunk = [0u8; 512];
	loop {
		let read = stream
			.read(&mut chunk)
			.map_err(|e| Error::Chat(format!("capture page request: {e}")))?;
		if read == 0 {
			return Ok(None);
		}
		buf.extend_from_slice(&chunk[..read]);
		if buf.windows(4).any(|window| window == b"\r\n\r\n") {
			break;
		}
		if buf.len() > MAX_REQUEST_BYTES {
			return Ok(None);
		}
	}
	if buf.len() > MAX_REQUEST_BYTES {
		return Ok(None);
	}
	Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

/// Loads the file named by a request target, or `None` for anything the
/// preview route would also 404: missing path, traversal, symlink, directory,
/// oversized file. The query string is ignored (cache busting).
fn load_requested_file(root: &SafePath, target: &str) -> Option<(PreviewMediaType, Vec<u8>)> {
	let path = target.split(['?', '#']).next().unwrap_or(target);
	let raw = path.strip_prefix('/')?;
	let decoded = decode_percent(raw)?;
	let relative = filesystem::validate_relative(&decoded).ok()?;
	if relative.as_str().is_empty() {
		return None;
	}
	let bytes = filesystem::read_regular_under(root, &relative, MAX_SERVE_BYTES).ok()?;
	Some((PreviewMediaType::for_path(relative.as_str()), bytes))
}

fn decode_percent(raw: &str) -> Option<String> {
	let bytes = raw.as_bytes();
	let mut out = Vec::with_capacity(bytes.len());
	let mut index = 0;
	while index < bytes.len() {
		if bytes[index] == b'%' {
			let high = hex_value(*bytes.get(index + 1)?)?;
			let low = hex_value(*bytes.get(index + 2)?)?;
			out.push(high * 16 + low);
			index += 3;
		} else {
			out.push(bytes[index]);
			index += 1;
		}
	}
	String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
	match byte {
		b'0'..=b'9' => Some(byte - b'0'),
		b'a'..=b'f' => Some(byte - b'a' + 10),
		b'A'..=b'F' => Some(byte - b'A' + 10),
		_ => None,
	}
}

fn write_response(
	stream: &mut TcpStream,
	status: &str,
	content_type: &str,
	body: &[u8],
	include_body: bool,
) -> Result<()> {
	let head = format!(
		"HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
		 Cache-Control: no-store\r\nContent-Security-Policy: {PREVIEW_CSP}\r\n\
		 Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
		 Connection: close\r\n\r\n",
		body.len()
	);
	stream
		.write_all(head.as_bytes())
		.map_err(|e| Error::Chat(format!("capture page response: {e}")))?;
	if include_body {
		stream.write_all(body).map_err(|e| Error::Chat(format!("capture page response: {e}")))?;
	}
	stream.flush().map_err(|e| Error::Chat(format!("capture page response: {e}")))
}

#[cfg(test)]
#[path = "preview.test.rs"]
mod test;
