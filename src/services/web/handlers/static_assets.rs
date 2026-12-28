//! Confined static-asset serving for the built SPA. Replaces tower-http's
//! `ServeDir`/`ServeFile` fallback: no directory listings, no symlink
//! following, bounded regular-file reads, and SPA fallback only to the asset
//! root's `index.html`.

use crate::{
	Error, Result,
	core::{
		handlers::filesystem::ConfinedDir,
		models::{
			config::{AssetsDir, DataDir},
			filesystem::{RelativePath, SafePath},
		},
	},
	services::web::{
		HttpServerState,
		middleware::{map_error, request_client_ip},
		rate_limit::{self, Limit},
	},
};
use axum::{
	body::Body,
	extract::Request,
	http::{Method, StatusCode, Uri, header},
	response::{IntoResponse, Response},
};

/// Largest static asset served from the asset root.
const ASSET_MAX_BYTES: u64 = 25 * 1024 * 1024;

/// Opens the asset root and enforces that it and the data root are canonically
/// disjoint in both directions. A missing asset directory returns `None` (the
/// server stays API-only).
pub fn open(data_dir: &DataDir, assets_dir: &AssetsDir) -> Result<Option<ConfinedDir>> {
	let Some(root) = ConfinedDir::try_open_trusted(assets_dir.as_ref())
		.map_err(|e| Error::Config(format!("ASSETS_DIR cannot be opened: {e}")))?
	else {
		return Ok(None);
	};

	ensure_disjoint(data_dir.as_ref(), assets_dir.as_ref())?;

	Ok(Some(root))
}

/// Rejects overlapping asset and data roots: neither may contain the other,
/// and they may not be the same directory.
fn ensure_disjoint(data_dir: &SafePath, assets_dir: &SafePath) -> Result<()> {
	// Trusted startup validation of operator-configured roots: canonicalize
	// both only to compare containment (including symlinked roots), never to
	// resolve request paths.
	let data = std::fs::canonicalize(data_dir.as_str())
		.map_err(|e| Error::Config(format!("DATA_DIR cannot be resolved: {e}")))?;
	let assets = std::fs::canonicalize(assets_dir.as_str())
		.map_err(|e| Error::Config(format!("ASSETS_DIR cannot be resolved: {e}")))?;

	if data == assets || assets.starts_with(&data) || data.starts_with(&assets) {
		return Err(Error::Config(
			"ASSETS_DIR and DATA_DIR must not overlap in either direction".to_string(),
		));
	}
	Ok(())
}

/// Rate-limited SPA fallback entry: one per-IP bucket at the asset tier before
/// the confined static serve path.
pub async fn serve_limited(state: &HttpServerState, site: &ConfinedDir, req: Request) -> Response {
	let key = match request_client_ip(state, &req) {
		Ok(ip) => format!("static:ip:{ip}"),
		Err(e) => return map_error(e),
	};
	let (limit, window) = Limit::Asset.preset();
	match rate_limit::check_limit(state, &key, u64::from(limit), window.as_secs()) {
		Ok(None) => {},
		Ok(Some(res)) => return res,
		Err(e) => return map_error(e),
	}
	let method = req.method().clone();
	let uri = req.uri().clone();
	serve(site, method, uri).await
}

/// Serves one request from the asset root. Only GET and HEAD are served;
/// unknown paths fall back to the root `index.html` for client-side routing.
pub async fn serve(site: &ConfinedDir, method: Method, uri: Uri) -> Response {
	if method != Method::GET && method != Method::HEAD {
		return StatusCode::NOT_FOUND.into_response();
	}
	let Some(requested) = decode_request_path(uri.path()) else {
		return StatusCode::NOT_FOUND.into_response();
	};

	let Ok(index) = RelativePath::try_new("index.html") else {
		return StatusCode::INTERNAL_SERVER_ERROR.into_response();
	};
	let (served, bytes) = if method == Method::HEAD {
		// HEAD only checks that a regular servable file exists; it never reads
		// the asset contents into memory.
		let fits = |path: &RelativePath| {
			site.regular_metadata(path).is_ok_and(|meta| meta.len() <= ASSET_MAX_BYTES)
		};
		let served = if !requested.as_str().is_empty() && fits(&requested) {
			requested
		} else if fits(&index) {
			index
		} else {
			return StatusCode::NOT_FOUND.into_response();
		};
		(served, Vec::new())
	} else if !requested.as_str().is_empty()
		&& let Ok(bytes) = site.read_bounded(&requested, ASSET_MAX_BYTES)
	{
		(requested, bytes)
	} else {
		match site.read_bounded(&index, ASSET_MAX_BYTES) {
			Ok(bytes) => (index, bytes),
			Err(_) => return StatusCode::NOT_FOUND.into_response(),
		}
	};

	let content_type = content_type_for(served.as_str());
	let body = if method == Method::HEAD {
		Body::empty()
	} else {
		Body::from(bytes)
	};
	([(header::CONTENT_TYPE, content_type)], body).into_response()
}

/// Percent-decodes a request path into a validated relative path. A trailing
/// slash or empty path maps to the asset root (so the SPA fallback serves
/// `index.html`); malformed encodings, NUL bytes, backslashes, and traversal
/// are rejected.
fn decode_request_path(raw: &str) -> Option<RelativePath> {
	let raw = raw.strip_prefix('/')?;
	let bytes = percent_decode(raw)?;
	let text = String::from_utf8(bytes).ok()?;
	if text.contains('\0') || text.contains('\\') {
		return None;
	}
	let trimmed = text.trim_start_matches('/');
	if trimmed.is_empty() || trimmed.ends_with('/') {
		return Some(RelativePath::root());
	}
	RelativePath::try_new(trimmed).ok()
}

fn percent_decode(raw: &str) -> Option<Vec<u8>> {
	let input = raw.as_bytes();
	let mut output = Vec::with_capacity(input.len());
	let mut i = 0;
	while i < input.len() {
		if input[i] == b'%' {
			if i + 2 >= input.len() {
				return None;
			}
			let high = hex_value(input[i + 1])?;
			let low = hex_value(input[i + 2])?;
			output.push((high << 4) | low);
			i += 3;
		} else {
			output.push(input[i]);
			i += 1;
		}
	}
	Some(output)
}

fn hex_value(byte: u8) -> Option<u8> {
	match byte {
		b'0'..=b'9' => Some(byte - b'0'),
		b'a'..=b'f' => Some(byte - b'a' + 10),
		b'A'..=b'F' => Some(byte - b'A' + 10),
		_ => None,
	}
}

fn content_type_for(path: &str) -> &'static str {
	let extension = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
	match extension.as_str() {
		"html" | "htm" => "text/html; charset=utf-8",
		"js" | "mjs" => "text/javascript; charset=utf-8",
		"css" => "text/css; charset=utf-8",
		"json" | "map" => "application/json",
		"svg" => "image/svg+xml",
		"png" => "image/png",
		"jpg" | "jpeg" => "image/jpeg",
		"gif" => "image/gif",
		"webp" => "image/webp",
		"bmp" => "image/bmp",
		"tif" | "tiff" => "image/tiff",
		"ico" => "image/x-icon",
		"avif" => "image/avif",
		"woff" => "font/woff",
		"woff2" => "font/woff2",
		"ttf" => "font/ttf",
		"otf" => "font/otf",
		"eot" => "application/vnd.ms-fontobject",
		"txt" => "text/plain; charset=utf-8",
		"xml" => "application/xml",
		"wasm" => "application/wasm",
		"webmanifest" => "application/manifest+json",
		"pdf" => "application/pdf",
		"zip" => "application/zip",
		"mp3" => "audio/mpeg",
		"mp4" => "video/mp4",
		"webm" => "video/webm",
		_ => "application/octet-stream",
	}
}

#[cfg(test)]
#[path = "static_assets.test.rs"]
mod tests;
