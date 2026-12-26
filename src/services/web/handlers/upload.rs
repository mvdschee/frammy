//! Shared multipart upload parsing: one file field per request, with the body
//! cap applied at the route (`filesystem::UPLOAD_BODY_LIMIT`).

use crate::services::web::middleware::error_json;
use axum::{
	body::Bytes,
	extract::Multipart,
	http::StatusCode,
	response::{IntoResponse, Response},
};

/// One file field parsed from a multipart form.
pub struct UploadField {
	/// The client-supplied file name, when the part carried one. Handlers
	/// validate it before it reaches core.
	pub file_name: Option<String>,
	pub bytes: Bytes,
}

/// Reads the next part from a multipart body. Parse failures return the
/// standard 400 envelope so every upload route answers the same way.
pub async fn next_upload_field(multipart: &mut Multipart) -> Result<Option<UploadField>, Response> {
	let field = match multipart.next_field().await {
		Ok(Some(field)) => field,
		Ok(None) => return Ok(None),
		Err(e) => return Err(invalid_upload(&e)),
	};
	let file_name = field.file_name().map(str::to_string);
	let bytes = match field.bytes().await {
		Ok(bytes) => bytes,
		Err(e) => return Err(invalid_upload(&e)),
	};
	Ok(Some(UploadField {
		file_name,
		bytes,
	}))
}

/// The standard "no file in upload" 400 response.
pub fn no_file_response() -> Response {
	(StatusCode::BAD_REQUEST, error_json("no file in upload")).into_response()
}

fn invalid_upload(error: &impl std::fmt::Display) -> Response {
	(StatusCode::BAD_REQUEST, error_json(&format!("invalid upload: {error}"))).into_response()
}
