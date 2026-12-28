//! Tavily provider: the REST adapter for the Tavily search API
//! (`/search`, `/extract`). Ported from the `.local/tavily.rs` prototype;
//! key handling and error mapping follow the provider adapters.

use crate::{
	Error, ProviderError, Result,
	core::models::providers::keys::ProviderApiKey,
	services::{
		providers::adapters::truncate_chars,
		search::{
			MaxFetchChars, Page, SearchHit, SearchOptions, SearchOutcome, SearchQuery, WebUrl,
			adapters::JsonAdapter,
		},
	},
};
use serde::{Deserialize, Serialize};

const BASE_URL: &str = "https://api.tavily.com";
/// Search depth: `basic`, one credit per call. `advanced` is a per-request
/// knob the tool layer does not expose yet.
const SEARCH_DEPTH: &str = "basic";
/// Basic extraction: cheaper; `advanced` targets pages basic cannot read.
const EXTRACT_DEPTH: &str = "basic";
/// Fetch returns the page as markdown, not raw HTML.
const EXTRACT_FORMAT: &str = "markdown";
/// Bounds on the provider's response fields: a provider can return more or
/// longer hits than requested, and those strings go back into the model's
/// context.
const MAX_SEARCH_HITS: usize = 20;
const TITLE_MAX_CHARS: usize = 512;
const URL_MAX_CHARS: usize = 2048;
const SNIPPET_MAX_CHARS: usize = 2000;
const PUBLISHED_MAX_CHARS: usize = 64;

/// One `/search` request body. The include flags stay off: the answer and
/// raw-content fields would only spend credits on things the tool layer
/// discards.
#[derive(Serialize)]
struct SearchBody<'a> {
	query: &'a str,
	max_results: u8,
	search_depth: &'a str,
	include_answer: bool,
	include_raw_content: bool,
}

/// One `/search` response: the hit list.
#[derive(Deserialize)]
struct SearchResponse {
	#[serde(default)]
	results: Vec<SearchWireHit>,
}

#[derive(Deserialize)]
struct SearchWireHit {
	title: String,
	url: String,
	#[serde(default)]
	content: String,
	#[serde(default)]
	published_date: Option<String>,
}

/// One `/extract` request body: a single URL keeps the tool simple; the
/// endpoint's 20-URL batching is unnecessary until the tool asks for more.
#[derive(Serialize)]
struct ExtractBody<'a> {
	urls: Vec<&'a str>,
	extract_depth: &'a str,
	format: &'a str,
	include_images: bool,
}

/// One `/extract` response: pages that extracted, plus per-URL failures.
#[derive(Deserialize)]
struct ExtractResponse {
	#[serde(default)]
	results: Vec<ExtractWirePage>,
	#[serde(default)]
	failed_results: Vec<ExtractWireFailed>,
}

#[derive(Deserialize)]
struct ExtractWirePage {
	#[serde(default)]
	raw_content: String,
}

#[derive(Deserialize)]
struct ExtractWireFailed {
	url: String,
	#[serde(default)]
	error: String,
}

/// `Clone` because the enum dispatches on it and a `reqwest::Client` is
/// cheaply clonable.
#[derive(Clone)]
pub struct TavilyProvider {
	inner: JsonAdapter,
}

impl TavilyProvider {
	/// `api_key` comes from the user's encrypted store, never from config.
	pub fn new(api_key: &ProviderApiKey) -> Self {
		Self {
			inner: JsonAdapter::new(BASE_URL, api_key),
		}
	}

	/// Web search. Returns titles, URLs and short descriptions.
	pub(super) async fn search(
		&self,
		query: &SearchQuery,
		opts: &SearchOptions,
	) -> Result<SearchOutcome> {
		let body = SearchBody {
			query: query.as_str(),
			max_results: opts.max_results,
			search_depth: SEARCH_DEPTH,
			include_answer: false,
			include_raw_content: false,
		};
		let res: SearchResponse = self.inner.post_json("/search", &body).await?;

		Ok(SearchOutcome {
			hits: res
				.results
				.into_iter()
				.take(MAX_SEARCH_HITS)
				.map(|hit| SearchHit {
					title: truncate_chars(&hit.title, TITLE_MAX_CHARS),
					url: truncate_chars(&hit.url, URL_MAX_CHARS),
					snippet: truncate_chars(&hit.content, SNIPPET_MAX_CHARS),
					published: hit
						.published_date
						.map(|date| truncate_chars(&date, PUBLISHED_MAX_CHARS))
						.filter(|date| !date.is_empty()),
				})
				.collect(),
		})
	}

	/// Fetches one page as markdown via `/extract`, truncated at the cap.
	pub(super) async fn fetch(&self, url: &WebUrl, max_chars: MaxFetchChars) -> Result<Page> {
		let url_str = url.to_string();
		let body = ExtractBody {
			urls: vec![url_str.as_str()],
			extract_depth: EXTRACT_DEPTH,
			format: EXTRACT_FORMAT,
			include_images: false,
		};
		let res: ExtractResponse = self.inner.post_json("/extract", &body).await?;

		if res.failed_results.into_iter().next().is_some() {
			// The provider's per-URL failure text is untrusted and can echo the
			// URL/content; classify it without carrying the text.
			return Err(Error::Provider(ProviderError::InvalidRequest));
		}

		let page = res
			.results
			.into_iter()
			.next()
			.ok_or(Error::Provider(ProviderError::InvalidResponse))?;

		let (markdown, truncated) = truncate(&page.raw_content, max_chars.value());
		Ok(Page {
			markdown,
			truncated,
		})
	}
}

/// Truncates on a char boundary; returns whether content was cut.
fn truncate(text: &str, max_chars: usize) -> (String, bool) {
	if text.chars().count() <= max_chars {
		return (text.to_owned(), false);
	}
	let cut = text.char_indices().nth(max_chars).map(|(i, _)| i).unwrap_or(text.len());
	(text[..cut].to_owned(), true)
}

#[cfg(test)]
#[path = "tavily.test.rs"]
mod tests;
