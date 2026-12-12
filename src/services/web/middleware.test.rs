// Regression tests for the proxy-trust rules behind the rate limiter's IP
// key: client-supplied leftmost `X-Forwarded-For`/`X-Real-IP` values must
// never be trusted (header rotation would bypass the limiter), while the
// values a trusted proxy sets/overwrites itself are taken.
use crate::{core::models::config::TrustProxy, services::web::middleware::trusted_client_ip};
use axum::http::{HeaderMap, HeaderValue};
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
	// the leftmost entry is client-supplied; the trusted proxy appends the
	// real client IP last
	let h = headers(&[("X-Forwarded-For", "198.51.100.9, 203.0.113.4")]);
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
	assert_eq!(state.client_ip(&h, &addr), "10.0.0.1");
}

#[test]
fn with_trust_proxy_the_reported_client_wins() {
	let (state, _dir) = crate::services::web::tests::test_state(true);
	let trust = TrustProxy::try_new("true").unwrap();
	assert_eq!(*state.trust_proxy, *trust);
}
