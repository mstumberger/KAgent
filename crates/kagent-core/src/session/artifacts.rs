//! Artifacts (media.md section 2): the files a model made, or the owner added, kept with the conversation and their provenance, in
//! `<sessions dir>/<sessionId>.artifacts/`, deleted with the session. Images follow the rules of `images.rs` (type, size, longest side,
//! re-encoding, no metadata); audio is kept as it came, within a size cap.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::images::{self, ImageError, MAX_SIDE};
use super::SessionStore;

mod sniff;
pub use sniff::{audio_type, is_audio_mp4, is_pdf, is_video_mp4, wav_seconds};

mod file_put;
pub use file_put::JobFile;

/// Artifacts in one conversation.
pub const MAX_ARTIFACTS: usize = 200;
/// Bytes of one audio file.
pub const MAX_AUDIO_BYTES: usize = 24 * 1024 * 1024;
/// Bytes of one PDF document (ocr.md section 12.6).
pub const MAX_PDF_BYTES: usize = 40 * 1024 * 1024;
/// Bytes of one video a media job made (media.md section 9.5).
pub const MAX_VIDEO_BYTES: usize = 100 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtifactKind {
    Image,
    Audio,
    /// A PDF, kept as it came (ocr.md section 12.6): only `read_text` reads it.
    Document,
    /// An MP4 video a media job made (media.md section 9.5), kept as it came.
    Video,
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
    /// The aspect ratio a video was asked for (`16:9`, `9:16`): the card's box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect: Option<String>,
}

impl ArtifactRef {
    /// The line a tool result ends with for this artifact; the transcript draws a card for it (media.md section 2).
    pub fn marker(&self) -> String {
        match self.kind {
            ArtifactKind::Image => format!("::artifact{{id=\"{}\" kind=\"image\" w=\"{}\" h=\"{}\"}}", self.id, self.width.unwrap_or(0), self.height.unwrap_or(0)),
            ArtifactKind::Audio => format!("::artifact{{id=\"{}\" kind=\"audio\" s=\"{}\"}}", self.id, self.seconds.map(|s| format!("{s:.1}")).unwrap_or_default()),
            ArtifactKind::Document => format!("::artifact{{id=\"{}\" kind=\"document\" bytes=\"{}\"}}", self.id, self.bytes),
            ArtifactKind::Video => format!(
                "::artifact{{id=\"{}\" kind=\"video\" s=\"{}\" aspect=\"{}\"}}",
                self.id,
                self.seconds.map(|s| format!("{s:.1}")).unwrap_or_default(),
                self.aspect.as_deref().unwrap_or("16:9")
            ),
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
    /// 415: a media job's file is not of the kind the job made (media.md section 9.5).
    #[error("the provider sent a {got} file where {want} was expected: it is not kept")]
    NotExpected { want: &'static str, got: &'static str },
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

pub(crate) fn clean(id: &str) -> String {
    id.chars().filter(char::is_ascii_alphanumeric).collect()
}

pub(crate) fn ext_of(mime: &str) -> &'static str {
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
        "video/mp4" => "mp4",
        _ => "bin",
    }
}

impl SessionStore {
    /// `<sessions dir>/<id>.artifacts`.
    pub fn artifacts_dir(&self, session_id: &str) -> PathBuf {
        self.dir.join(format!("{}.artifacts", super::sanitize(session_id)))
    }

    pub(crate) async fn artifact_count(&self, session_id: &str) -> usize {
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
            aspect: None,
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

    /// Where the stored file is, with its description and its file name (`<id>.<ext>`, made here, never the owner's or a provider's
    /// name): the route streams it from here instead of reading it into memory (review 1 of media jobs, S4).
    pub async fn artifact_path(&self, session_id: &str, artifact_id: &str) -> Result<(std::path::PathBuf, ArtifactRef, String), ArtifactError> {
        let artifact = self.artifact_ref(session_id, artifact_id).await?;
        let name = format!("{}.{}", clean(&artifact.id), ext_of(&artifact.mime));
        let path = self.artifacts_dir(session_id).join(&name);
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Err(ArtifactError::NotFound(artifact_id.to_string()));
        }
        Ok((path, artifact, name))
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
