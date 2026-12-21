//! Tavily provider: the REST adapter for the Tavily search API
//! (`/search`, `/extract`). Ported from the `.local/tavily.rs` prototype;
//! key handling and error mapping follow the provider adapters.

use crate::{
	Error, Result,
	core::models::providers::keys::ProviderApiKey,
	services::search::{
		MaxFetchChars, Page, SearchHit, SearchOptions, SearchOutcome, SearchQuery, WebUrl,
		adapters::JsonAdapter,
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
				.map(|hit| SearchHit {
					title: hit.title,
					url: hit.url,
					snippet: hit.content,
					published: hit.published_date,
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

		if let Some(failed) = res.failed_results.into_iter().next() {
			let reason = if failed.error.is_empty() {
				"extraction failed".to_string()
			} else {
				failed.error
			};
			return Err(Error::Provider(format!("extract {}: {reason}", failed.url)));
		}

		let page = res.results.into_iter().next().ok_or_else(|| {
			Error::Provider("extract returned no page and no failure report".to_string())
		})?;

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
