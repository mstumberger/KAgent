//! `GET /api/whats-new` (api.md section 32): the embedded list, read-only, the owner's token (the guard of the API table).

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::server::{ApiResult, HttpError};

pub async fn get() -> ApiResult<Response> {
    match super::shipped() {
        Ok(list) => Ok((StatusCode::OK, Json(list)).into_response()),
        Err(why) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "whats_new_invalid", why.to_string())),
    }
}
