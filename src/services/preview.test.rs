use super::*;
use crate::utils::{TestDir, write_test_file};
use std::net::ToSocketAddrs;

fn send_request(addr: SocketAddr, request: &str) -> Result<(String, Vec<u8>)> {
	let mut stream = TcpStream::connect(addr)
		.map_err(|e| Error::Chat(format!("cannot connect to the capture server: {e}")))?;
	stream
		.set_read_timeout(Some(Duration::from_secs(5)))
		.map_err(|e| Error::Chat(format!("cannot configure test connection: {e}")))?;
	stream
		.write_all(request.as_bytes())
		.map_err(|e| Error::Chat(format!("cannot send the test request: {e}")))?;
	let _ = stream.shutdown(std::net::Shutdown::Write);
	let mut response = Vec::new();
	let mut chunk = [0u8; 1024];
	loop {
		match stream.read(&mut chunk) {
			Ok(0) => break,
			Ok(read) => response.extend_from_slice(&chunk[..read]),
			// A reset after the response is fully written is still a complete
			// response for `Connection: close`.
			Err(e) if e.kind() == ErrorKind::ConnectionReset => break,
			Err(e) => {
				return Err(Error::Chat(format!("cannot read the test response: {e}")));
			},
		}
	}
	let split = response.windows(4).position(|window| window == b"\r\n\r\n").ok_or_else(|| {
		Error::Chat("capture server response has no header terminator".to_string())
	})?;
	let head = String::from_utf8(response[..split].to_vec())
		.map_err(|_| Error::Chat("capture server response head is not UTF-8".to_string()))?;
	Ok((head, response[split + 4..].to_vec()))
}

fn site(dir: &TestDir) -> Result<SafePath> {
	write_test_file(&dir.path_str(), "site/index.html", b"<!doctype html><h1>hello</h1>")?;
	write_test_file(&dir.path_str(), "site/style.css", b"body { margin: 0; }")?;
	write_test_file(&dir.path_str(), "site/my page.html", b"<h1>spaced</h1>")?;
	write_test_file(&dir.path_str(), "site/img.png", b"\x89PNG\r\n\x1a\n")?;
	write_test_file(&dir.path_str(), "secret.txt", b"secret")?;
	fs_helpers(&dir.path_str())
}

fn fs_helpers(base: &str) -> Result<SafePath> {
	let site = filesystem::safe_path(base, "site")?;
	filesystem::create_root_dir(&filesystem::safe_path(base, "site/sub")?)?;
	// A symlink inside the workspace must never be followed by the server.
	// foxguard: ignore[rs/no-path-traversal]
	let link = site.as_str().to_string() + "/link.html";
	// foxguard: ignore[rs/no-path-traversal]
	let target = base.to_string() + "/secret.txt";
	std::os::unix::fs::symlink(&target, &link)
		.map_err(|e| Error::Chat(format!("cannot create test symlink: {e}")))?;
	Ok(site)
}

fn addr_of(server: &CaptureServer) -> Result<SocketAddr> {
	server
		.bypass_host()
		.to_socket_addrs()
		.ok()
		.and_then(|mut addrs| addrs.next())
		.ok_or_else(|| Error::Chat("capture server address did not parse".to_string()))
}

fn find_header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
	head.lines().find_map(|line| {
		let (key, value) = line.split_once(':')?;
		key.eq_ignore_ascii_case(name).then(|| value.trim())
	})
}

#[test]
fn page_url_encodes_the_page_name_and_uses_loopback() -> Result<()> {
	let dir = TestDir::named("frammy-capture-server-url")?;
	let site = site(&dir)?;
	let server = CaptureServer::start(&site, &RelativePath::try_new("my page.html")?)?;
	let url = server.page_url();
	assert!(url.starts_with("http://127.0.0.1:"), "{url}");
	assert!(url.ends_with("/my%20page.html"), "{url}");
	Ok(())
}

#[test]
fn serves_workspace_files_with_the_preview_csp() -> Result<()> {
	let dir = TestDir::named("frammy-capture-server-serve")?;
	let site = site(&dir)?;
	let server = CaptureServer::start(&site, &RelativePath::try_new("index.html")?)?;
	let addr = addr_of(&server)?;

	let (head, body) = send_request(addr, "GET /index.html HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
	assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
	assert_eq!(find_header(&head, "content-type"), Some("text/html"));
	assert_eq!(find_header(&head, "cache-control"), Some("no-store"));
	assert_eq!(find_header(&head, "content-security-policy"), Some(PREVIEW_CSP));
	assert_eq!(find_header(&head, "referrer-policy"), Some("no-referrer"));
	assert_eq!(find_header(&head, "x-content-type-options"), Some("nosniff"));
	assert_eq!(body, b"<!doctype html><h1>hello</h1>");

	// Query strings (cache busting) are ignored.
	let (head, body) =
		send_request(addr, "GET /index.html?bust=123 HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
	assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
	assert_eq!(body, b"<!doctype html><h1>hello</h1>");

	// Relative assets keep their real content types.
	let (head, body) = send_request(addr, "GET /style.css HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
	assert_eq!(find_header(&head, "content-type"), Some("text/css"));
	assert_eq!(body, b"body { margin: 0; }");
	let (head, _) = send_request(addr, "GET /img.png HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
	assert_eq!(find_header(&head, "content-type"), Some("image/png"));

	// HEAD returns headers with the length but no body.
	let (head, body) = send_request(addr, "HEAD /index.html HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
	assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
	assert_eq!(find_header(&head, "content-length"), Some("29"));
	assert!(body.is_empty());
	Ok(())
}

#[test]
fn refuses_missing_traversal_symlinks_and_directories() -> Result<()> {
	let dir = TestDir::named("frammy-capture-server-refuse")?;
	let site = site(&dir)?;
	let server = CaptureServer::start(&site, &RelativePath::try_new("index.html")?)?;
	let addr = addr_of(&server)?;

	for target in [
		"/missing.html",
		"/sub",
		"/sub/",
		"/..%2Fsecret.txt",
		"/%2e%2e/secret.txt",
		"/link.html",
		"/",
	] {
		let (head, body) =
			send_request(addr, &format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n"))?;
		assert!(head.starts_with("HTTP/1.1 404 Not Found"), "{target}: {head}");
		assert_eq!(find_header(&head, "content-security-policy"), Some(PREVIEW_CSP));
		assert!(body.is_empty(), "{target}");
	}

	let (head, _) = send_request(addr, "POST /index.html HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
	assert!(head.starts_with("HTTP/1.1 405 Method Not Allowed"), "{head}");
	Ok(())
}

#[test]
fn dropping_the_server_closes_the_port() -> Result<()> {
	let dir = TestDir::named("frammy-capture-server-drop")?;
	let site = site(&dir)?;
	let server = CaptureServer::start(&site, &RelativePath::try_new("index.html")?)?;
	let addr = addr_of(&server)?;
	assert!(TcpStream::connect(addr).is_ok());
	drop(server);
	assert!(TcpStream::connect(addr).is_err());
	Ok(())
}
