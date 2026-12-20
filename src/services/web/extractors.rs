//! JSON body extractor with sanitized rejections (hides struct internals from
//! clients).

// JSON body extraction with sanitized rejections. Axum's built-in `Json`
// rejection text leaks the request struct's field names, expected types and
// serde parse positions verbatim (CWE-209); every handler deserializes bodies
// through this wrapper instead, so the client only ever sees a generic
// envelope while the full rejection goes to tracing for debugging.
// Domain-level validation errors (e.g. `Error::Auth`'s "password must be at
// least 8 characters") stay client-visible on purpose — only struct internals
// are hidden here.
use crate::services::web::middleware::error_json;
use axum::{
	extract::{FromRequest, Request, rejection::JsonRejection},
	response::{IntoResponse, Response},
};

pub struct AppJson<T>(pub T);

impl<S, T> FromRequest<S> for AppJson<T>
where
	S: Send + Sync,
	T: serde::de::DeserializeOwned,
{
	type Rejection = Response;

	async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
		match axum::Json::<T>::from_request(req, state).await {
			Ok(axum::Json(value)) => Ok(Self(value)),
			Err(rejection) => Err(json_rejection_response(rejection)),
		}
	}
}

/// Generic client response for a body rejection. Status only reaches the log:
/// the rejection text can quote request values (serde_json names the offending
/// value), which is user content.
fn json_rejection_response(rejection: JsonRejection) -> Response {
	tracing::debug!("json body rejected: {}", rejection.status());
	(rejection.status(), error_json("invalid request body")).into_response()
}
