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

/// Reads the single file field a one-file upload may carry and rejects a
/// request that sends another part. Every client uploads one file per request
/// (`uploadFile` appends one `file` field), so the routes match that shape.
pub async fn single_upload_field(
	multipart: &mut Multipart,
) -> Result<Option<UploadField>, Response> {
	let Some(field) = next_upload_field(multipart).await? else {
		return Ok(None);
	};
	match multipart.next_field().await {
		Ok(None) => Ok(Some(field)),
		Ok(Some(_)) => Err(invalid_upload(&"only one file per upload")),
		Err(e) => Err(invalid_upload(&e)),
	}
}

/// Reads the next part from a multipart body. Parse failures return the
/// standard 400 envelope so every upload route answers the same way.
async fn next_upload_field(multipart: &mut Multipart) -> Result<Option<UploadField>, Response> {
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
	tracing::debug!("invalid upload rejected: {error}");
	(StatusCode::BAD_REQUEST, error_json("invalid upload")).into_response()
}
