use super::*;

#[test]
fn search_query_trims_and_rejects_empty() {
	assert_eq!(SearchQuery::try_new("  rust async  ").unwrap().as_str(), "rust async");
	assert!(SearchQuery::try_new("   ").is_err());
}

#[test]
fn search_query_rejects_overlong() {
	let long = "a".repeat(600);
	assert!(SearchQuery::try_new(&long).is_err());
	assert!(SearchQuery::try_new(&"a".repeat(512)).is_ok());
}

#[test]
fn web_url_accepts_http_and_https() {
	assert!(WebUrl::try_new("https://example.com/page").is_ok());
	assert!(WebUrl::try_new("http://example.com/").is_ok());
}

#[test]
fn web_url_rejects_other_schemes_and_garbage() {
	assert!(WebUrl::try_new("ftp://example.com/file").is_err());
	assert!(WebUrl::try_new("file:///etc/passwd").is_err());
	assert!(WebUrl::try_new("not a url").is_err());
	assert!(WebUrl::try_new("   ").is_err());
}

#[test]
fn fetch_cap_rejects_zero_and_huge() {
	assert!(MaxFetchChars::try_new(0).is_err());
	assert!(MaxFetchChars::try_new(1_000_001).is_err());
	assert_eq!(MaxFetchChars::try_new(50_000).unwrap().value(), 50_000);
}

#[test]
fn for_id_dispatches_tavily_and_rejects_unknown() {
	let id = ProviderId::try_new("tavily").unwrap();
	let key = ProviderApiKey::try_new("tvly-key").unwrap();
	assert!(matches!(
		RegisteredSearchProvider::for_id(&id, &key),
		Ok(RegisteredSearchProvider::Tavily(_))
	));
	assert!(RegisteredSearchProvider::known_id(&id));

	let other = ProviderId::try_new("unknownsearch").unwrap();
	assert!(RegisteredSearchProvider::for_id(&other, &key).is_err());
	assert!(!RegisteredSearchProvider::known_id(&other));
}

#[test]
fn for_id_rejects_empty_key() {
	let id = ProviderId::try_new("tavily").unwrap();
	let key = ProviderApiKey::new(String::new());
	assert!(RegisteredSearchProvider::for_id(&id, &key).is_err());
}
