//! Search providers: the public surface for web search and page fetch.
//! Adapters are an implementation detail; callers use [`RegisteredSearchProvider`].

use crate::{
	Error, Result,
	core::models::providers::keys::{ProviderApiKey, ProviderId},
	newtype,
};
use std::{
	fmt,
	future::Future,
	net::{Ipv4Addr, Ipv6Addr},
};
pub use tavily::TavilyProvider;
use url::{Host, Url};

pub mod adapters;
pub mod tavily;

/// Upper bound on one `web_search` query, so a single tool call cannot flood
/// the provider request.
const QUERY_MAX_CHARS: usize = 512;
/// Upper bound on the character cap a `web_fetch` may run with: a cap of
/// zero would return nothing, and anything near a million characters would
/// blow the model's context budget anyway.
const FETCH_CAP_HARD_MAX: usize = 1_000_000;
/// Longest web address accepted from a tool argument.
const WEB_URL_MAX_CHARS: usize = 2048;

// --- Registration ---
//
// Adding a search provider takes three edits, all in this module tree: a
// `SearchProvider` impl (its own file), a variant here and an arm in
// `for_id`. No code outside this module changes.

#[derive(Clone)]
pub enum RegisteredSearchProvider {
	Tavily(TavilyProvider),
}

/// Keyed search providers reject an empty key with the same message
/// `load_key` produces, so callers may pass the empty key they fall back to
/// for keyless providers.
fn require_key<'a>(id: &ProviderId, key: &'a ProviderApiKey) -> Result<&'a ProviderApiKey> {
	(!key.expose().trim().is_empty())
		.then_some(key)
		.ok_or_else(|| Error::NotFound(format!("no api key configured for search provider {id}")))
}

impl RegisteredSearchProvider {
	/// Builds the search provider registered under `id`, using the user's
	/// stored key.
	pub fn for_id(id: &ProviderId, api_key: &ProviderApiKey) -> Result<Self> {
		match id.as_str() {
			"tavily" => Ok(Self::Tavily(TavilyProvider::new(require_key(id, api_key)?))),
			other => {
				Err(Error::NotFound(format!("unknown or unconfigured search provider `{other}`")))
			},
		}
	}

	/// Whether `id` is a registered search provider at all. The settings
	/// type alone cannot know the provider set, so the admin save path
	/// checks this here — a deliberate handler-level rule.
	pub fn known_id(id: &ProviderId) -> bool {
		matches!(id.as_str(), "tavily")
	}
}

/// The two web actions, dispatched on the registered provider.
pub trait SearchProvider {
	/// Web search: titles, URLs and short descriptions.
	fn search(
		&self,
		query: &SearchQuery,
		opts: &SearchOptions,
	) -> impl Future<Output = Result<SearchOutcome>> + Send;

	/// Fetches one page as markdown, truncated at the cap.
	fn fetch(
		&self,
		url: &WebUrl,
		max_chars: MaxFetchChars,
	) -> impl Future<Output = Result<Page>> + Send;
}

impl SearchProvider for RegisteredSearchProvider {
	fn search(
		&self,
		query: &SearchQuery,
		opts: &SearchOptions,
	) -> impl Future<Output = Result<SearchOutcome>> + Send {
		match self {
			Self::Tavily(provider) => provider.search(query, opts),
		}
	}

	fn fetch(
		&self,
		url: &WebUrl,
		max_chars: MaxFetchChars,
	) -> impl Future<Output = Result<Page>> + Send {
		match self {
			Self::Tavily(provider) => provider.fetch(url, max_chars),
		}
	}
}

// --- Shared types ---

/// A search query: trimmed, non-empty, bounded so one tool call cannot
/// flood the request. Construction is the validation.
pub struct SearchQuery(String);

impl SearchQuery {
	pub fn try_new(raw: &str) -> Result<Self> {
		let query = raw.trim();
		if query.is_empty() {
			return Err(Error::Chat("search query must not be empty".to_string()));
		}
		if query.chars().count() > QUERY_MAX_CHARS {
			return Err(Error::Chat(format!(
				"search query too long (max {} characters)",
				QUERY_MAX_CHARS
			)));
		}
		Ok(Self(query.to_string()))
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}
}

/// A web page address the fetch tool may request: a parseable URL whose
/// scheme is http or https, bounded in length. Local/private-literal targets
/// are rejected as defense in depth; this cannot prove the search provider's
/// own destination policy (see `docs/provider-policy.md`). Construction is the
/// validation; no unchecked side door exists.
pub struct WebUrl(Url);

impl WebUrl {
	pub fn try_new(raw: &str) -> Result<Self> {
		let raw = raw.trim();
		if raw.chars().count() > WEB_URL_MAX_CHARS {
			return Err(Error::Chat(format!(
				"web address too long (max {WEB_URL_MAX_CHARS} characters)"
			)));
		}
		let url = Url::parse(raw).map_err(|_| Error::Chat("invalid web address".to_string()))?;
		match url.scheme() {
			"http" | "https" => {},
			other => return Err(Error::Chat(format!("unsupported web address scheme `{other}`"))),
		}
		if let Some(host) = url.host()
			&& is_local_host(host)
		{
			return Err(Error::Chat(
				"web address must not target a local or private host".to_string(),
			));
		}
		Ok(Self(url))
	}
}

/// Defense in depth for literal local/private destinations. Hostnames that
/// resolve to private addresses are not resolved here; the search provider's
/// destination policy remains the boundary.
fn is_local_host(host: Host<&str>) -> bool {
	match host {
		Host::Domain(domain) => {
			let domain = domain.trim_end_matches('.').to_ascii_lowercase();
			domain == "localhost" || domain.ends_with(".localhost")
		},
		Host::Ipv4(addr) => is_local_ipv4(addr),
		Host::Ipv6(addr) => is_local_ipv6(addr),
	}
}

fn is_local_ipv4(addr: Ipv4Addr) -> bool {
	let octets = addr.octets();
	addr.is_loopback()
		|| addr.is_private()
		|| addr.is_link_local()
		|| addr.is_unspecified()
		|| addr.is_broadcast()
		|| addr.is_multicast()
		|| (octets[0] == 100 && (64..=127).contains(&octets[1]))
		|| (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
}

fn is_local_ipv6(addr: Ipv6Addr) -> bool {
	if addr.is_loopback() || addr.is_unspecified() || addr.is_multicast() {
		return true;
	}
	if let Some(v4) = addr.to_ipv4_mapped() {
		return is_local_ipv4(v4);
	}
	let segments = addr.segments();
	(segments[0] & 0xfe00) == 0xfc00 || (segments[0] & 0xffc0) == 0xfe80
}

impl fmt::Display for WebUrl {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		self.0.fmt(f)
	}
}

/// Search knobs. They stay server-side constants; nothing user-facing yet.
#[derive(Debug, Clone, Copy)]
pub struct SearchOptions {
	pub max_results: u8,
}

/// Cap on the characters `fetch` returns: construction is the validation,
/// so no call site can pass an unbounded cap.
newtype!(
	/// Max characters a page fetch returns to the model.
	MaxFetchChars(usize),
	derive(Copy, Eq)
);

impl MaxFetchChars {
	pub fn try_new(value: usize) -> Result<Self> {
		if value == 0 {
			return Err(Error::Chat("fetch character cap must be greater than zero".to_string()));
		}
		if value > FETCH_CAP_HARD_MAX {
			return Err(Error::Chat(format!(
				"fetch character cap too large (max {})",
				FETCH_CAP_HARD_MAX
			)));
		}
		Ok(Self(value))
	}

	pub const fn value(self) -> usize {
		self.0
	}
}

/// One search hit: what the model needs to decide what to fetch.
#[derive(Debug, Clone)]
pub struct SearchHit {
	pub title: String,
	pub url: String,
	pub snippet: String,
	/// Publication date when the provider supplies one.
	pub published: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchOutcome {
	pub hits: Vec<SearchHit>,
}

/// One fetched page: markdown content, truncated at the cap when needed.
#[derive(Debug, Clone)]
pub struct Page {
	pub markdown: String,
	pub truncated: bool,
}

#[cfg(test)]
#[path = "search.test.rs"]
mod tests;
