//! Artifacts (media.md section 2): the files a model made, or the owner added, kept with the conversation and their provenance, in
//! `<sessions dir>/<sessionId>.artifacts/`, deleted with the session. Images follow the rules of `images.rs` (type, size, longest side,
//! re-encoding, no metadata); audio is kept as it came, within a size cap.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::images::{self, ImageError, MAX_SIDE};
use super::SessionStore;

/// Artifacts in one conversation.
pub const MAX_ARTIFACTS: usize = 200;
/// Bytes of one audio file.
pub const MAX_AUDIO_BYTES: usize = 24 * 1024 * 1024;
/// Bytes of one PDF document (ocr.md section 12.6).
pub const MAX_PDF_BYTES: usize = 40 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtifactKind {
    Image,
    Audio,
    /// A PDF, kept as it came (ocr.md section 12.6): only `read_text` reads it.
    Document,
}

/// Which model made it (`provider` is `upload` for a file the owner added).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MadeBy {
    pub provider: String,
    pub model: String,
}

impl MadeBy {
    pub fn upload() -> Self {
        Self { provider: "upload".into(), model: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactRef {
    pub id: String,
    pub kind: ArtifactKind,
    pub mime: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    pub made_by: MadeBy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// RFC 3339.
    pub at: String,
    /// The name of an uploaded file, as the owner knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ArtifactRef {
    /// The line a tool result ends with for this artifact; the transcript draws a card for it (media.md section 2).
    pub fn marker(&self) -> String {
        match self.kind {
            ArtifactKind::Image => format!("::artifact{{id=\"{}\" kind=\"image\" w=\"{}\" h=\"{}\"}}", self.id, self.width.unwrap_or(0), self.height.unwrap_or(0)),
            ArtifactKind::Audio => format!("::artifact{{id=\"{}\" kind=\"audio\" s=\"{}\"}}", self.id, self.seconds.map(|s| format!("{s:.1}")).unwrap_or_default()),
            ArtifactKind::Document => format!("::artifact{{id=\"{}\" kind=\"document\" bytes=\"{}\"}}", self.id, self.bytes),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    /// 413.
    #[error("the file is {0} bytes; the limit is {1} MB: send a smaller one")]
    TooLarge(usize, usize),
    /// 415.
    #[error("only PNG, JPEG and WebP images, WAV, MP3, OGG, WebM, M4A and FLAC audio and PDF documents are accepted: convert the file and send it again")]
    UnsupportedType,
    /// 400.
    #[error("the file could not be read ({0}): send another one")]
    Unreadable(String),
    /// 404.
    #[error("no artifact {0} in this conversation")]
    NotFound(String),
    /// 409.
    #[error("this conversation holds {MAX_ARTIFACTS} artifacts, the most there can be: delete the conversation, or start another")]
    Full,
    #[error("{0}")]
    Io(String),
}

impl From<ImageError> for ArtifactError {
    fn from(e: ImageError) -> Self {
        match e {
            ImageError::TooLarge(n) => Self::TooLarge(n, images::MAX_UPLOAD_BYTES / 1024 / 1024),
            ImageError::UnsupportedType => Self::UnsupportedType,
            ImageError::Unreadable(why) => Self::Unreadable(why),
            ImageError::NotFound(id) => Self::NotFound(id),
            ImageError::TooMany(_) => Self::Full,
            ImageError::Io(why) => Self::Io(why),
        }
    }
}

/// A PDF by its first bytes (`%PDF-`), whatever the file is called.
pub fn is_pdf(b: &[u8]) -> bool {
    b.starts_with(b"%PDF-")
}

/// The audio type of a file by its first bytes: `(mime, extension)`; `None` when it is none of the six.
pub fn audio_type(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        Some(("audio/wav", "wav"))
    } else if b.len() >= 4 && (&b[0..3] == b"ID3" || (b[0] == 0xFF && b[1] & 0xE0 == 0xE0)) {
        Some(("audio/mpeg", "mp3"))
    } else if b.len() >= 4 && &b[0..4] == b"OggS" {
        Some(("audio/ogg", "ogg"))
    } else if b.len() >= 4 && b[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        Some(("audio/webm", "webm"))
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
        Some(("audio/mp4", "m4a"))
    } else if b.len() >= 4 && &b[0..4] == b"fLaC" {
        Some(("audio/flac", "flac"))
    } else {
        None
    }
}

/// The length of a WAV file in seconds, from its header; `None` for another format or a header that does not say.
pub fn wav_seconds(b: &[u8]) -> Option<f64> {
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut at, mut rate_bytes, mut data) = (12usize, 0u32, None);
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes(b[at + 4..at + 8].try_into().ok()?) as usize;
        match &b[at..at + 4] {
            b"fmt " if at + 20 <= b.len() => rate_bytes = u32::from_le_bytes(b[at + 16..at + 20].try_into().ok()?),
            b"data" => {
                data = Some(size.min(b.len().saturating_sub(at + 8)));
                break;
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    (rate_bytes > 0).then(|| data.map(|d| d as f64 / f64::from(rate_bytes))).flatten()
}

fn clean(id: &str) -> String {
    id.chars().filter(char::is_ascii_alphanumeric).collect()
}

fn ext_of(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "audio/wav" => "wav",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/webm" => "webm",
        "audio/mp4" => "m4a",
        "audio/flac" => "flac",
        "application/pdf" => "pdf",
        _ => "bin",
    }
}

impl SessionStore {
    /// `<sessions dir>/<id>.artifacts`.
    pub fn artifacts_dir(&self, session_id: &str) -> PathBuf {
        self.dir.join(format!("{}.artifacts", super::sanitize(session_id)))
    }

    async fn artifact_count(&self, session_id: &str) -> usize {
        let Ok(mut entries) = tokio::fs::read_dir(self.artifacts_dir(session_id)).await else { return 0 };
        let mut n = 0;
        while let Ok(Some(e)) = entries.next_entry().await {
            if e.file_name().to_string_lossy().ends_with(".json") {
                n += 1;
            }
        }
        n
    }

    /// Keep `bytes` as an artifact of the session: an image is checked and re-encoded as every image is, audio is kept as it is.
    pub async fn put_artifact(&self, session_id: &str, bytes: Vec<u8>, made_by: MadeBy, prompt: Option<String>, name: Option<String>) -> Result<ArtifactRef, ArtifactError> {
        if self.artifact_count(session_id).await >= MAX_ARTIFACTS {
            return Err(ArtifactError::Full);
        }
        let io = |e: std::io::Error| ArtifactError::Io(e.to_string());
        let (kind, mime, bytes, width, height, seconds) = if is_pdf(&bytes) {
            if bytes.len() > MAX_PDF_BYTES {
                return Err(ArtifactError::TooLarge(bytes.len(), MAX_PDF_BYTES / 1024 / 1024));
            }
            (ArtifactKind::Document, "application/pdf".to_string(), bytes, None, None, None)
        } else if let Some((mime, _)) = audio_type(&bytes) {
            if bytes.len() > MAX_AUDIO_BYTES {
                return Err(ArtifactError::TooLarge(bytes.len(), MAX_AUDIO_BYTES / 1024 / 1024));
            }
            let seconds = wav_seconds(&bytes);
            (ArtifactKind::Audio, mime.to_string(), bytes, None, None, seconds)
        } else {
            let enc = tokio::task::spawn_blocking(move || images::reencode(&bytes, MAX_SIDE, false)).await.map_err(|e| ArtifactError::Io(e.to_string()))??;
            (ArtifactKind::Image, enc.mime.to_string(), enc.bytes, Some(enc.width), Some(enc.height), None)
        };
        let dir = self.artifacts_dir(session_id);
        tokio::fs::create_dir_all(&dir).await.map_err(io)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let artifact = ArtifactRef {
            id: id.clone(),
            kind,
            bytes: bytes.len() as u64,
            width,
            height,
            seconds,
            made_by,
            prompt: prompt.map(|p| p.chars().take(4000).collect()),
            at: chrono::Local::now().to_rfc3339(),
            name: name.map(|n| n.chars().take(120).collect()),
            mime: mime.clone(),
        };
        tokio::fs::write(dir.join(format!("{id}.{}", ext_of(&mime))), &bytes).await.map_err(io)?;
        tokio::fs::write(dir.join(format!("{id}.json")), serde_json::to_vec(&artifact).map_err(|e| ArtifactError::Io(e.to_string()))?).await.map_err(io)?;
        Ok(artifact)
    }

    pub async fn artifact_ref(&self, session_id: &str, artifact_id: &str) -> Result<ArtifactRef, ArtifactError> {
        let raw = tokio::fs::read(self.artifacts_dir(session_id).join(format!("{}.json", clean(artifact_id)))).await.map_err(|_| ArtifactError::NotFound(artifact_id.to_string()))?;
        serde_json::from_slice(&raw).map_err(|e| ArtifactError::Io(e.to_string()))
    }

    /// The stored file and its description.
    pub async fn artifact_file(&self, session_id: &str, artifact_id: &str) -> Result<(Vec<u8>, ArtifactRef), ArtifactError> {
        let artifact = self.artifact_ref(session_id, artifact_id).await?;
        let path = self.artifacts_dir(session_id).join(format!("{}.{}", clean(&artifact.id), ext_of(&artifact.mime)));
        let bytes = tokio::fs::read(path).await.map_err(|_| ArtifactError::NotFound(artifact_id.to_string()))?;
        Ok((bytes, artifact))
    }

    pub(super) async fn remove_artifacts(&self, session_id: &str) {
        let _ = tokio::fs::remove_dir_all(self.artifacts_dir(session_id)).await;
    }
}

#[cfg(test)]
mod tests;
