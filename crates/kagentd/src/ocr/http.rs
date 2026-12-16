//! The routes of local OCR (ocr.md section 10.4), behind the bearer token like the rest. The work is in `Ocr`.

use std::sync::Arc;

use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::{plain, OcrError, ReadOptions};
use crate::local_models::http::http_error;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

/// The biggest image `read_text` and the Try it button take.
pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// A little over it, so the 413 below names the limit.
pub const UPLOAD_BODY_BYTES: usize = MAX_IMAGE_BYTES + 1024 * 1024;

/// `GET /api/ocr`.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(st.ocr.view().await)).into_response())
}

/// `GET /api/ocr/licence`: the full licence as `{text, source}`, shown as plain text. It reaches out only because this was asked (the
/// owner's click on "Show the full licence"); the card never calls it by itself.
pub async fn licence(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let (text, source) = st.ocr.licence().await.map_err(ocr_error)?;
    Ok((StatusCode::OK, Json(json!({"text": text, "source": source}))).into_response())
}

/// `POST /api/ocr/install {what: "ocria"|"tessdata", licenceAccepted?}`: 202 when the work has started.
pub async fn install(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let what = body.get("what").and_then(Value::as_str).ok_or_else(|| bad_request("what required: ocria or tessdata"))?;
    let accepted = body.get("licenceAccepted").and_then(Value::as_bool).unwrap_or(false);
    st.ocr.install(what, accepted).await.map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"what": what}))).into_response())
}

/// `DELETE /api/ocr/{what}`.
pub async fn remove(State(st): State<Arc<AppState>>, Path(what): Path<String>) -> ApiResult<Response> {
    st.ocr.remove(&what).await.map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// The HTTP error of an OCR error.
pub fn ocr_error(e: OcrError) -> HttpError {
    match e {
        OcrError::NotInstalled(m) => HttpError(StatusCode::CONFLICT, "not_installed", m),
        OcrError::Failed(m) => HttpError(StatusCode::BAD_GATEWAY, "ocr_failed", m),
    }
}

/// `POST /api/ocr/read`: one image in the multipart field `image`; the answer is the page and its `plain` text.
pub async fn read(State(st): State<Arc<AppState>>, mut form: Multipart) -> ApiResult<Response> {
    let field = loop {
        match form.next_field().await.map_err(|e| bad_request(format!("the upload could not be read ({e}): send one file in the field `image`")))? {
            Some(f) if f.name() == Some("image") => break f,
            Some(_) => continue,
            None => return Err(bad_request("no image: send it in the multipart field `image`")),
        }
    };
    let bytes = field.bytes().await.map_err(|e| HttpError(StatusCode::PAYLOAD_TOO_LARGE, "too_large", format!("the upload was cut ({e}): the limit is 20 MB")))?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(HttpError(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "the image is over 20 MB".into()));
    }
    let mime = super::sniff(&bytes).ok_or_else(|| HttpError(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_type", "only PNG, JPEG and WebP images are read".into()))?;
    let page = st.ocr.read_bytes(&bytes, mime, &ReadOptions { markdown: true }).await.map_err(ocr_error)?;
    let mut answer = serde_json::to_value(&page).unwrap_or(Value::Null);
    answer["plain"] = json!(plain(&page));
    Ok((StatusCode::OK, Json(answer)).into_response())
}

/// `POST /api/document-password/:id` (ocr.md section 12.10): the owner's password for a PDF a call waits on, or `{cancel: true}`. The body
/// is taken as bytes and parsed by `Passwords::answer`, whose errors are fixed words: the password is never echoed or logged.
pub async fn password(State(st): State<Arc<AppState>>, Path(id): Path<String>, body: axum::body::Bytes) -> ApiResult<Response> {
    match st.ocr.passwords.answer(&id, &body) {
        Ok(()) => Ok((StatusCode::OK, Json(json!({"ok": true}))).into_response()),
        Err((404, why)) => Err(crate::server::not_found(why)),
        Err((_, why)) => Err(bad_request(why)),
    }
}
