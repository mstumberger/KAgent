//! `GET /api/whats-new` (api.md section 32): the embedded list, read-only, the owner's token (the guard of the API table). Always 200: a list
//! that is not valid is served empty (`whats_new::shipped`), with one line in the log.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::server::ApiResult;

pub async fn get() -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(super::shipped())).into_response())
}
