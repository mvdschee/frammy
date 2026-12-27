use super::{AllowedOrigins, DataDir, StoreDbPath, StoreKeyPath, TrustProxy, WebOrigin};
use crate::{
	Error,
	core::{
		handlers::filesystem::validate_relative,
		models::filesystem::{RelativePath, SafePath},
	},
};

#[test]
fn store_paths_are_single_files_inside_the_data_dir() -> crate::Result<()> {
	let dir = DataDir::try_new("/data")?;
	let db = StoreDbPath::try_new(&dir, &validate_relative("store.db")?)?;
	let db: &SafePath = db.as_ref();
	assert_eq!(db.as_str(), "/data/store.db");

	let key = StoreKeyPath::try_new(&dir, &validate_relative("store.key")?)?;
	let key: &SafePath = key.as_ref();
	assert_eq!(key.as_str(), "/data/store.key");
	Ok(())
}

#[test]
fn store_paths_reject_nested_or_empty_names() {
	let dir = DataDir::try_new("/data").unwrap();
	assert!(matches!(
		StoreDbPath::try_new(&dir, &validate_relative("nested/store.db").unwrap()),
		Err(Error::Config(_))
	));
	assert!(matches!(StoreKeyPath::try_new(&dir, &RelativePath::root()), Err(Error::Config(_))));
}

#[test]
fn origins_are_normalized_as_scheme_host_effective_port() -> crate::Result<()> {
	let origin = WebOrigin::try_new("HTTPS://Example.COM:443/")?;
	assert_eq!(origin.to_string(), "https://example.com");
	let origin = WebOrigin::try_new("http://[::1]:3000")?;
	assert_eq!(origin.to_string(), "http://[::1]:3000");
	let origins = AllowedOrigins::try_new("https://Example.com:443, https://example.com")?;
	assert_eq!(origins.origins().len(), 1);
	assert!(origins.is_https_only());
	Ok(())
}

#[test]
fn origins_reject_unsafe_shapes_and_insecure_non_loopback_deployments() {
	for raw in [
		"",
		"null",
		"http://example.com/path",
		"http://user:pass@example.com",
		"http://example.com?x=1",
		"http://example.com#frag",
		"http://*.example.com",
		"ftp://example.com",
		"http://example.com:0",
		"https://example.com,http://localhost:3000",
		"http://example.com",
	] {
		assert!(AllowedOrigins::try_new(raw).is_err(), "{raw:?} must be rejected");
	}
	for raw in [
		"http://localhost:3000",
		"http://127.0.0.1:3000",
		"http://[::1]:3000",
		"http://app.localhost:3000",
		"https://frammy.example.com",
	] {
		assert!(AllowedOrigins::try_new(raw).is_ok(), "{raw:?} must be accepted");
	}
}

#[test]
fn origin_allowlist_matches_normalized_effective_ports() {
	let origins = AllowedOrigins::try_new("https://frammy.example.com").unwrap();
	assert!(origins.allows_header("https://FRAMMY.example.com:443"));
	assert!(origins.allows_header("https://frammy.example.com"));
	assert!(!origins.allows_header("http://frammy.example.com"));
	assert!(!origins.allows_header("https://frammy.example.com:8443"));
	assert!(!origins.allows_header("https://frammy.example.com.evil.test"));
	assert!(!origins.allows_header("null"));
	assert!(!origins.allows_header("https://frammy.example.com/path"));
}

#[test]
fn proxy_trust_mode_is_a_single_explicit_switch() -> crate::Result<()> {
	assert_eq!(TrustProxy::try_new("off")?, TrustProxy::Off);
	assert_eq!(TrustProxy::try_new("OFF")?, TrustProxy::Off);
	assert_eq!(TrustProxy::try_new("cf")?, TrustProxy::Cf);
	assert_eq!(TrustProxy::try_new("x-forwarded-for")?, TrustProxy::XForwardedFor);
	assert!(TrustProxy::try_new("true").is_err());
	assert!(TrustProxy::try_new("false").is_err());
	assert!(TrustProxy::try_new("x-forward-for").is_err());
	Ok(())
}
