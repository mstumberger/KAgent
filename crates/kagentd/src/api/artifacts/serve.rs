//! The file of an artifact as the route serves it (media.md section 2, review 1 of media jobs S4): streamed from disk (a 100 MB video
//! is never read into memory), one byte range when asked (206, so a video can seek), `X-Content-Type-Options: nosniff` and
//! `Content-Disposition: inline` with a name the daemon made (`<id>.<ext>`).

use axum::body::Body;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use kagent_core::session::SessionStore;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::http_error;
use crate::server::{ApiResult, HttpError};

/// One range of `bytes=` against a file of `len` bytes, as `(start, end)` inclusive; `None` without a header, `Err` when it does not fit
/// (416). Several ranges are not served (the whole file is, as a 200).
pub fn range_of(header: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else { return Ok(None) };
    if spec.contains(',') || len == 0 {
        return Ok(None);
    }
    let (a, b) = spec.split_once('-').ok_or(())?;
    let (a, b) = (a.trim(), b.trim());
    let (start, end) = match (a.is_empty(), b.is_empty()) {
        (true, false) => {
            let n: u64 = b.parse().map_err(|_| ())?;
            if n == 0 {
                return Err(());
            }
            (len.saturating_sub(n), len - 1)
        }
        (false, _) => {
            let start: u64 = a.parse().map_err(|_| ())?;
            let end = if b.is_empty() { len - 1 } else { b.parse::<u64>().map_err(|_| ())?.min(len - 1) };
            (start, end)
        }
        (true, true) => return Err(()),
    };
    if start > end || start >= len {
        return Err(());
    }
    Ok(Some((start, end)))
}

/// `GET /api/sessions/:id/artifacts/:artifactId` with the request's headers.
pub async fn serve_file(store: &SessionStore, session_id: &str, artifact_id: &str, headers: &HeaderMap) -> ApiResult<Response> {
    let (path, artifact, name) = store.artifact_path(session_id, artifact_id).await.map_err(http_error)?;
    let mut file = tokio::fs::File::open(&path).await.map_err(|_| crate::server::not_found(format!("artifact {artifact_id} not found")))?;
    let len = file.metadata().await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?.len();
    let fixed = [
        (header::CONTENT_TYPE, artifact.mime.clone()),
        (header::CACHE_CONTROL, "private".to_string()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        (header::CONTENT_DISPOSITION, format!("inline; filename=\"{name}\"")),
        (header::ACCEPT_RANGES, "bytes".to_string()),
    ];
    let asked = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    match range_of(asked, len) {
        Err(()) => Ok((StatusCode::RANGE_NOT_SATISFIABLE, fixed, [(header::CONTENT_RANGE, format!("bytes */{len}"))], Body::empty()).into_response()),
        Ok(None) => {
            let body = Body::from_stream(tokio_util::io::ReaderStream::new(file));
            Ok((StatusCode::OK, fixed, [(header::CONTENT_LENGTH, len.to_string())], body).into_response())
        }
        Ok(Some((start, end))) => {
            file.seek(std::io::SeekFrom::Start(start)).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
            let body = Body::from_stream(tokio_util::io::ReaderStream::new(file.take(end - start + 1)));
            let ranged = [(header::CONTENT_LENGTH, (end - start + 1).to_string()), (header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"))];
            Ok((StatusCode::PARTIAL_CONTENT, fixed, ranged, body).into_response())
        }
    }
}
