//! The artifact routes (media.md section 2, api.md section 3): upload an audio file to a conversation, serve an artifact and its
//! description, send one to Telegram on the owner's click. The work is in functions over the session store and the bot, tested
//! without a server (`artifacts/tests.rs`); the handlers wrap them.

mod serve;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_serve;

use serve::serve_file;

use std::sync::Arc;

use axum::extract::{Multipart, Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::session::artifacts::{audio_type, is_pdf, ArtifactError, ArtifactKind, ArtifactRef, MadeBy};
use kagent_core::session::SessionStore;

use crate::bots::telegram::Bot;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

/// The body of an upload: the PDF limit (40 MB, the largest) and a little more, so the 413 names the limit.
pub const UPLOAD_BODY_BYTES: usize = 41 * 1024 * 1024;

pub fn http_error(e: ArtifactError) -> HttpError {
    let (status, code) = match &e {
        ArtifactError::TooLarge(..) => (StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
        ArtifactError::UnsupportedType | ArtifactError::NotExpected { .. } => (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_type"),
        ArtifactError::Unreadable(_) => (StatusCode::BAD_REQUEST, "invalid_input"),
        ArtifactError::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
        ArtifactError::Full => (StatusCode::CONFLICT, "conflict"),
        ArtifactError::Io(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
    };
    HttpError(status, code, e.to_string())
}

/// Store an uploaded audio file in the session: the session must exist, and the file must be audio (images go to `/images`).
pub async fn upload(store: &SessionStore, session_id: &str, bytes: Vec<u8>, name: Option<String>) -> ApiResult<ArtifactRef> {
    store.meta(session_id).await.map_err(|e| not_found(format!("{e:#}")))?;
    if audio_type(&bytes).is_none() && !is_pdf(&bytes) {
        return Err(HttpError(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_type", "only WAV, MP3, OGG, WebM, M4A and FLAC audio and PDF documents are accepted here (images are sent with the images route)".into()));
    }
    store.put_artifact(session_id, bytes, MadeBy::upload(), None, name).await.map_err(http_error)
}

/// `POST /api/sessions/:id/artifacts`: one file in the multipart field `file`.
pub async fn post_artifact(State(st): State<Arc<AppState>>, Path(id): Path<String>, mut form: Multipart) -> ApiResult<Response> {
    let field = loop {
        match form.next_field().await.map_err(|e| bad_request(format!("the upload could not be read ({e}): send one file in the field `file`")))? {
            Some(f) if f.name() == Some("file") => break f,
            Some(_) => continue,
            None => return Err(bad_request("no file: send the audio in the multipart field `file`")),
        }
    };
    let name = field.file_name().map(str::to_string);
    let bytes = field.bytes().await.map_err(|e| HttpError(StatusCode::PAYLOAD_TOO_LARGE, "too_large", format!("the upload was cut ({e}): the limit is 24 MB for audio and 40 MB for a PDF, send a smaller file")))?;
    let artifact = upload(st.agent.store(), &id, bytes.to_vec(), name).await?;
    Ok((StatusCode::OK, Json(artifact)).into_response())
}

/// The description of an artifact, as `GET .../meta` serves it.
pub async fn serve_meta(store: &SessionStore, session_id: &str, artifact_id: &str) -> ApiResult<Response> {
    let artifact = store.artifact_ref(session_id, artifact_id).await.map_err(http_error)?;
    Ok(([(header::CACHE_CONTROL, "private")], Json(artifact)).into_response())
}

/// `GET /api/sessions/:id/artifacts/:artifactId`: the file.
pub async fn get_artifact(State(st): State<Arc<AppState>>, Path((id, artifact_id)): Path<(String, String)>, headers: axum::http::HeaderMap) -> ApiResult<Response> {
    serve_file(st.agent.store(), &id, &artifact_id, &headers).await
}

/// `GET /api/sessions/:id/artifacts/:artifactId/meta`.
pub async fn get_artifact_meta(State(st): State<Arc<AppState>>, Path((id, artifact_id)): Path<(String, String)>) -> ApiResult<Response> {
    serve_meta(st.agent.store(), &id, &artifact_id).await
}

/// The most a bot may upload to Telegram (Bot API: 50 MB for a file sent by multipart).
pub const TELEGRAM_MAX_BYTES: u64 = 50 * 1024 * 1024;

/// The file sent to the paired chat: `photo`, `voice` (OGG and MP3: Telegram plays those as voice notes) or `document`.
pub async fn send_to_telegram(store: &SessionStore, bot: &Bot, session_id: &str, artifact_id: &str) -> ApiResult<Value> {
    send_within(store, bot, session_id, artifact_id, TELEGRAM_MAX_BYTES).await
}

/// `send_to_telegram` with the cap `max`: a larger file (a video can be 100 MB) is not read nor sent, and the answer says where it is on
/// this machine (review 1).
pub(crate) async fn send_within(store: &SessionStore, bot: &Bot, session_id: &str, artifact_id: &str, max: u64) -> ApiResult<Value> {
    let Some(pairing) = bot.paired() else {
        return Err(HttpError(StatusCode::CONFLICT, "conflict", "Telegram is not set up: pair the bot in Settings -> Telegram first".into()));
    };
    let (path, a, _) = store.artifact_path(session_id, artifact_id).await.map_err(http_error)?;
    if a.bytes > max {
        let mb = |b: u64| b.div_ceil(1024 * 1024);
        let what = if a.kind == ArtifactKind::Video { "video" } else { "file" };
        return Err(HttpError(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("not sent: Telegram takes files up to {} MB and this {what} is {} MB; open it on this machine: {}", mb(max), mb(a.bytes), path.display()),
        ));
    }
    let (bytes, a) = store.artifact_file(session_id, artifact_id).await.map_err(http_error)?;
    let (field, ext) = match (a.kind, a.mime.as_str()) {
        (ArtifactKind::Image, _) => ("photo", if a.mime == "image/png" { "png" } else { "jpg" }),
        (ArtifactKind::Audio, "audio/ogg") => ("voice", "ogg"),
        (ArtifactKind::Audio, "audio/mpeg") => ("voice", "mp3"),
        (ArtifactKind::Audio, _) => ("document", "audio"),
        (ArtifactKind::Document, _) => ("document", "pdf"),
        // No conversion (media.md section 9.5): Telegram gets the MP4 as a file.
        (ArtifactKind::Video, _) => ("document", "mp4"),
    };
    let name = a.name.clone().unwrap_or_else(|| format!("{}.{ext}", &a.id[..8.min(a.id.len())]));
    bot.api().send_file(pairing.chat_id, field, &name, &a.mime, bytes).await.map_err(|e| HttpError(StatusCode::BAD_GATEWAY, "telegram_failed", format!("Telegram did not take the file: {e}")))?;
    Ok(json!({"sent": true, "as": field}))
}

use serde_json::{json, Value};

/// `POST /api/sessions/:id/artifacts/:artifactId/telegram`: only on the owner's click.
pub async fn post_artifact_telegram(State(st): State<Arc<AppState>>, Path((id, artifact_id)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    Ok(Json(send_to_telegram(st.agent.store(), &st.bots.bot, &id, &artifact_id).await?))
}
