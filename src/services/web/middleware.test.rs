// Regression tests for the proxy-trust rules behind the rate limiter's IP
// key: TRUST_PROXY selects which header names the visitor, client-supplied
// chains are read from the right, and malformed selected headers fail closed.
use crate::{
	Error,
	core::models::config::TrustProxy,
	services::web::middleware::{map_error, resolve_client_ip},
};
use axum::{
	body::to_bytes,
	http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
};
use std::net::{IpAddr, SocketAddr};

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
	let mut map = HeaderMap::new();
	for (name, value) in pairs {
		map.insert(
			HeaderName::from_bytes(name.as_bytes()).unwrap(),
			HeaderValue::from_str(value).unwrap(),
		);
	}
	map
}

fn headers_multi(pairs: &[(&str, &str)]) -> HeaderMap {
	let mut map = HeaderMap::new();
	for (name, value) in pairs {
		map.append(
			HeaderName::from_bytes(name.as_bytes()).unwrap(),
			HeaderValue::from_str(value).unwrap(),
		);
	}
	map
}

fn off() -> TrustProxy {
	TrustProxy::try_new("off").unwrap()
}

fn cf() -> TrustProxy {
	TrustProxy::try_new("cf").unwrap()
}

fn xff() -> TrustProxy {
	TrustProxy::try_new("x-forwarded-for").unwrap()
}

fn ip_of(trust: &TrustProxy, headers: &HeaderMap, peer: &str) -> Option<IpAddr> {
	resolve_client_ip(trust, headers, peer.parse().unwrap()).ok()
}

#[test]
fn trust_proxy_off_ignores_all_forwarding_headers() {
	let h = headers(&[
		("CF-Connecting-IP", "203.0.113.7"),
		("X-Forwarded-For", "203.0.113.7"),
		("X-Real-IP", "203.0.113.7"),
	]);
	assert_eq!(ip_of(&off(), &h, "198.51.100.1"), Some("198.51.100.1".parse().unwrap()));
}

#[test]
fn cf_uses_only_cf_connecting_ip() {
	let h = headers(&[("CF-Connecting-IP", "203.0.113.7"), ("X-Forwarded-For", "9.9.9.9")]);
	assert_eq!(ip_of(&cf(), &h, "198.51.100.1"), Some("203.0.113.7".parse().unwrap()));
}

#[test]
fn cf_missing_multiple_or_malformed_header_fails_closed() {
	let peer = "198.51.100.1";
	assert!(ip_of(&cf(), &headers(&[]), peer).is_none());
	assert!(ip_of(&cf(), &headers(&[("CF-Connecting-IP", "not-an-ip")]), peer).is_none());
	let duplicate =
		headers_multi(&[("CF-Connecting-IP", "203.0.113.7"), ("CF-Connecting-IP", "203.0.113.8")]);
	assert!(ip_of(&cf(), &duplicate, peer).is_none());
}

#[test]
fn xff_takes_the_rightmost_entry() {
	// the trusted proxy appends the real client IP last; the leftmost entries
	// are client-supplied and must not be trusted
	let h = headers(&[("X-Forwarded-For", "1.1.1.1, 2.2.2.2, 203.0.113.4")]);
	assert_eq!(ip_of(&xff(), &h, "10.0.0.1"), Some("203.0.113.4".parse().unwrap()));
}

#[test]
fn xff_combines_repeated_headers_in_wire_order() {
	let h =
		headers_multi(&[("X-Forwarded-For", "203.0.113.4"), ("X-Forwarded-For", "198.51.100.9")]);
	assert_eq!(ip_of(&xff(), &h, "10.0.0.1"), Some("198.51.100.9".parse().unwrap()));
}

#[test]
fn xff_malformed_chains_fail_closed() {
	let peer = "10.0.0.1";
	let cases = [
		"",
		"203.0.113.4, not-an-ip",
		"not-an-ip, 203.0.113.4",
		"203.0.113.4,",
		", 203.0.113.4",
		"203.0.113.4:8080",
	];
	for case in cases {
		let h = headers(&[("X-Forwarded-For", case)]);
		assert!(ip_of(&xff(), &h, peer).is_none(), "chain {case:?} must fail closed");
	}
	assert!(ip_of(&xff(), &headers(&[]), peer).is_none(), "missing header must fail closed");
}

#[test]
fn xff_chain_is_bounded() {
	let long = std::iter::repeat_n("203.0.113.4", 65).collect::<Vec<_>>().join(", ");
	let h = headers(&[("X-Forwarded-For", &long)]);
	assert!(ip_of(&xff(), &h, "10.0.0.1").is_none());
}

#[test]
fn ipv4_mapped_ipv6_addresses_are_normalized() {
	let h = headers(&[("X-Forwarded-For", "203.0.113.4")]);
	assert_eq!(ip_of(&xff(), &h, "::ffff:10.0.0.1"), Some("203.0.113.4".parse().unwrap()));
	let h = headers(&[("X-Forwarded-For", "::ffff:203.0.113.4")]);
	assert_eq!(ip_of(&xff(), &h, "10.0.0.1"), Some("203.0.113.4".parse().unwrap()));
}

#[test]
fn spoofed_x_real_ip_is_ignored() {
	let h = headers(&[("X-Real-IP", "198.51.100.9")]);
	// X-Real-IP is never read; the selected header is missing so it fails closed
	assert!(ip_of(&xff(), &h, "10.0.0.1").is_none());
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
	assert_eq!(state.client_ip(&h, &addr).unwrap().to_string(), "10.0.0.1");
}

#[test]
fn with_trust_proxy_the_selected_header_wins() {
	let (state, _dir) = crate::services::web::tests::test_state(true);
	let h = headers(&[("X-Forwarded-For", "203.0.113.7")]);
	let addr: SocketAddr = "10.0.0.1:50000".parse().unwrap();
	assert_eq!(state.client_ip(&h, &addr).unwrap().to_string(), "203.0.113.7");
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

	let (status, body) = mapped(Error::Provider(crate::ProviderError::InvalidRequest)).await;
	assert_eq!(status, StatusCode::BAD_GATEWAY);
	assert_eq!(body["error"], "provider rejected the request");
	assert_eq!(body["code"], "provider_invalid_request");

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
