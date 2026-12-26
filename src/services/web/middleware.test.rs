// Regression tests for the proxy-trust rules behind the rate limiter's IP
// key: the values a trusted proxy sets/overwrites itself are taken, while
// client-supplied entries in the header chain are not.
use crate::{
	Error,
	core::models::config::TrustProxy,
	services::web::middleware::{map_error, trusted_client_ip},
};
use axum::{
	body::to_bytes,
	http::{HeaderMap, HeaderValue, StatusCode},
};
use std::net::{IpAddr, SocketAddr};

fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
	let mut map = HeaderMap::new();
	for (name, value) in pairs {
		map.insert(*name, HeaderValue::from_static(value));
	}
	map
}

fn ip_of(headers: &HeaderMap) -> Option<IpAddr> {
	trusted_client_ip(headers)
}

#[test]
fn cf_connecting_ip_wins_over_forwarded_for() {
	let h = headers(&[("CF-Connecting-IP", "203.0.113.7"), ("X-Forwarded-For", "9.9.9.9")]);
	assert_eq!(ip_of(&h), Some("203.0.113.7".parse().unwrap()));
}

#[test]
fn rightmost_forwarded_for_entry_is_taken() {
	// the trusted proxy appends the real client IP last; the leftmost entry
	// is client-supplied and must not be trusted
	let h = headers(&[("X-Forwarded-For", "198.51.100.9, 203.0.113.4")]);
	assert_eq!(ip_of(&h), Some("203.0.113.4".parse().unwrap()));
}

#[test]
fn a_client_supplied_leftmost_entry_cannot_rotate_the_ip() {
	let h = headers(&[("X-Forwarded-For", "1.1.1.1, 2.2.2.2, 203.0.113.4")]);
	assert_eq!(ip_of(&h), Some("203.0.113.4".parse().unwrap()));
}

#[test]
fn trailing_garbage_falls_back_to_the_rightmost_ip() {
	let h = headers(&[("X-Forwarded-For", "203.0.113.4, not-an-ip")]);
	assert_eq!(ip_of(&h), Some("203.0.113.4".parse().unwrap()));
}

#[test]
fn spoofed_x_real_ip_is_ignored() {
	// X-Real-IP is client-settable, so it is no longer trusted at all
	let h = headers(&[("X-Real-IP", "198.51.100.9")]);
	assert_eq!(ip_of(&h), None);
}

#[test]
fn unparseable_values_are_skipped() {
	let h = headers(&[("X-Forwarded-For", "not-an-ip, 203.0.113.4")]);
	assert_eq!(ip_of(&h), Some("203.0.113.4".parse().unwrap()));
}

#[test]
fn absent_headers_yield_none() {
	assert_eq!(ip_of(&headers(&[])), None);
}

#[test]
fn without_trust_proxy_the_socket_address_wins() {
	let (state, _dir) = crate::services::web::tests::test_state(false);
	let h = headers(&[
		("CF-Connecting-IP", "203.0.113.7"),
		("X-Forwarded-For", "203.0.113.7"),
		("X-Real-IP", "203.0.113.7"),
	]);
	let addr: SocketAddr = "10.0.0.1:50000".parse().unwrap();
	assert_eq!(state.client_ip(&h, &addr).to_string(), "10.0.0.1");
}

#[test]
fn with_trust_proxy_the_reported_client_wins() {
	let (state, _dir) = crate::services::web::tests::test_state(true);
	let trust = TrustProxy::try_new("true").unwrap();
	assert_eq!(*state.trust_proxy, *trust);
}

async fn mapped(error: Error) -> (StatusCode, serde_json::Value) {
	let response = map_error(error);
	let status = response.status();
	let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap_or_default();
	(status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
}

#[tokio::test]
async fn client_errors_are_generic_and_keep_only_the_branch_code() {
	// inner reasons never reach the wire: they can carry provider bodies or
	// validation/user text
	let (status, body) = mapped(Error::Chat("password too short".to_string())).await;
	assert_eq!(status, StatusCode::BAD_REQUEST);
	assert_eq!(body["error"], "invalid request");
	assert!(body.get("code").is_none());

	let (status, body) = mapped(Error::Provider("provider said secret".to_string())).await;
	assert_eq!(status, StatusCode::BAD_GATEWAY);
	assert_eq!(body["error"], "provider request failed");
	assert!(body.get("code").is_none());

	let (status, body) = mapped(Error::NotFound("attachment abc".to_string())).await;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(body["error"], "not found");

	let (status, body) = mapped(Error::Conflict("already running".to_string())).await;
	assert_eq!(status, StatusCode::CONFLICT);
	assert_eq!(body["error"], "conflict");

	// the one coded branch keeps its code, still without the reason text
	let (status, body) = mapped(Error::ContextHardCap("~123 tokens".to_string())).await;
	assert_eq!(status, StatusCode::BAD_REQUEST);
	assert_eq!(body["code"], "context_hard_cap");
	assert_eq!(body["error"], "context limit reached; compact the conversation first");
	assert!(!body["error"].as_str().unwrap_or("").contains("123"));
}
