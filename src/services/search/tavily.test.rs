use super::{MAX_SEARCH_HITS, SNIPPET_MAX_CHARS, TITLE_MAX_CHARS, TavilyProvider, truncate};
use crate::{
	Error, ProviderError,
	core::models::providers::keys::ProviderApiKey,
	services::search::{MaxFetchChars, SearchOptions, SearchQuery, WebUrl, adapters::JsonAdapter},
};
use std::{
	io::{BufRead, BufReader, Read, Write},
	net::TcpListener,
};

#[test]
fn truncates_on_char_boundary() {
	let (out, cut) = truncate("héllo wörld", 5);
	assert_eq!(out, "héllo");
	assert!(cut);
}

#[test]
fn leaves_short_text_alone() {
	let (out, cut) = truncate("short", 50);
	assert_eq!(out, "short");
	assert!(!cut);
}

fn spawn_mock(response_body: String) -> String {
	let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
	let addr = listener.local_addr().expect("addr");
	std::thread::spawn(move || {
		let (sock, _) = listener.accept().expect("accept");
		let mut reader = BufReader::new(sock.try_clone().expect("clone"));
		let mut line = String::new();
		let mut content_length = 0usize;
		loop {
			reader.read_line(&mut line).expect("header");
			let header = line.trim();
			if header.is_empty() {
				break;
			}
			if let Some(value) = header.strip_prefix("content-length:") {
				content_length = value.trim().parse().expect("content-length");
			}
			line.clear();
		}
		let mut body = vec![0u8; content_length];
		reader.read_exact(&mut body).expect("request body");
		let response = format!(
			"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{response_body}",
			response_body.len()
		);
		let mut sock = sock;
		sock.write_all(response.as_bytes()).expect("response");
	});
	format!("http://{addr}")
}

fn tavily_for(base_url: String) -> crate::Result<TavilyProvider> {
	Ok(TavilyProvider {
		inner: JsonAdapter::new(base_url, &ProviderApiKey::try_new("tvly-key")?),
	})
}

#[tokio::test]
async fn search_and_fetch_responses_are_bounded() -> crate::Result<()> {
	let long_title = "t".repeat(TITLE_MAX_CHARS + 50);
	let long_snippet = "s".repeat(SNIPPET_MAX_CHARS + 50);
	let hits: Vec<String> = (0..MAX_SEARCH_HITS + 5)
		.map(|i| {
			format!(
				r#"{{"title":"{long_title}","url":"https://example.com/{i}","content":"{long_snippet}"}}"#
			)
		})
		.collect();
	let body = format!(r#"{{"results":[{}]}}"#, hits.join(","));
	let base_url = spawn_mock(body);
	let provider = tavily_for(base_url)?;
	let outcome = provider
		.search(
			&SearchQuery::try_new("rust")?,
			&SearchOptions {
				max_results: 5,
			},
		)
		.await?;
	assert_eq!(outcome.hits.len(), MAX_SEARCH_HITS);
	assert_eq!(outcome.hits[0].title.chars().count(), TITLE_MAX_CHARS);
	assert_eq!(outcome.hits[0].snippet.chars().count(), SNIPPET_MAX_CHARS);

	let raw = "x".repeat(500);
	let body = format!(r#"{{"results":[{{"raw_content":"{raw}"}}],"failed_results":[]}}"#);
	let base_url = spawn_mock(body);
	let provider = tavily_for(base_url)?;
	let page = provider
		.fetch(&WebUrl::try_new("https://example.com/")?, MaxFetchChars::try_new(100)?)
		.await?;
	assert_eq!(page.markdown.chars().count(), 100);
	assert!(page.truncated);

	// A provider per-URL failure becomes a typed generic error, not raw text.
	let body = r#"{"results":[],"failed_results":[{"url":"https://example.com/","error":"s3cr3t provider reason"}]}"#.to_string();
	let base_url = spawn_mock(body);
	let provider = tavily_for(base_url)?;
	let err = provider
		.fetch(&WebUrl::try_new("https://example.com/")?, MaxFetchChars::try_new(100)?)
		.await
		.expect_err("failed extract");
	assert!(matches!(err, Error::Provider(ProviderError::InvalidRequest)));
	assert!(!err.to_string().contains("s3cr3t"));
	Ok(())
}
