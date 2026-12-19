//! The file a media job made, kept as an artifact (media.md section 9.5): checked against the kind the JOB expects by its first 16 bytes,
//! size-capped, renamed into place and never read into memory. A file that is not what the job made is refused (415), never guessed.

use std::path::Path;

use tokio::io::AsyncReadExt;

use super::{audio_type, ext_of, is_audio_mp4, is_video_mp4, ArtifactError, ArtifactKind, ArtifactRef, MadeBy, MAX_ARTIFACTS, MAX_AUDIO_BYTES, MAX_VIDEO_BYTES};
use crate::session::SessionStore;

/// What a job's file must be, and the rest the description keeps.
#[derive(Debug, Clone)]
pub struct JobFile {
    pub expect: ArtifactKind,
    pub made_by: MadeBy,
    pub prompt: Option<String>,
    /// The length that was asked for (no probe reads the file).
    pub seconds: Option<f64>,
    /// A video's aspect ratio (`16:9`, `9:16`).
    pub aspect: Option<String>,
}

fn is_ftyp(head: &[u8]) -> bool {
    head.len() >= 8 && &head[4..8] == b"ftyp"
}

fn kind_word(head: &[u8]) -> &'static str {
    if is_video_mp4(head) {
        "video"
    } else if is_ftyp(head) && !is_audio_mp4(head) {
        "unknown"
    } else if audio_type(head).is_some() {
        "audio"
    } else if super::is_pdf(head) {
        "PDF"
    } else {
        "unknown"
    }
}

/// The mime type of `head` when it is what `expect` asks for, with the size cap of that kind.
fn checked(head: &[u8], expect: ArtifactKind) -> Result<(&'static str, usize), ArtifactError> {
    match expect {
        ArtifactKind::Video if is_video_mp4(head) => Ok(("video/mp4", MAX_VIDEO_BYTES)),
        // An `ftyp` file is music only with an audio brand, whatever `audio_type` says of every `ftyp` file (a picture is not music).
        ArtifactKind::Audio if !is_ftyp(head) || is_audio_mp4(head) => audio_type(head).map(|(m, _)| (m, MAX_AUDIO_BYTES)).ok_or(ArtifactError::NotExpected { want: "audio", got: kind_word(head) }),
        ArtifactKind::Video => Err(ArtifactError::NotExpected { want: "a video", got: kind_word(head) }),
        ArtifactKind::Audio => Err(ArtifactError::NotExpected { want: "audio", got: kind_word(head) }),
        // Pictures and documents do not come from jobs.
        ArtifactKind::Image | ArtifactKind::Document => Err(ArtifactError::UnsupportedType),
    }
}

impl SessionStore {
    /// Keep the file at `path` (a job's `.part`, in this session's artifacts folder or on the same disk) as an artifact of the kind the
    /// job expects. The file is removed whatever the outcome: kept by the rename, or deleted after a refusal.
    pub async fn put_artifact_file(&self, session_id: &str, path: &Path, job: JobFile) -> Result<ArtifactRef, ArtifactError> {
        let out = self.put_file_inner(session_id, path, job).await;
        if out.is_err() {
            let _ = tokio::fs::remove_file(path).await;
        }
        out
    }

    async fn put_file_inner(&self, session_id: &str, path: &Path, job: JobFile) -> Result<ArtifactRef, ArtifactError> {
        let io = |e: std::io::Error| ArtifactError::Io(e.to_string());
        if self.artifact_count(session_id).await >= MAX_ARTIFACTS {
            return Err(ArtifactError::Full);
        }
        let mut f = tokio::fs::File::open(path).await.map_err(io)?;
        let len = f.metadata().await.map_err(io)?.len() as usize;
        let mut head = [0u8; 16];
        let mut got = 0;
        while got < head.len() {
            let n = f.read(&mut head[got..]).await.map_err(io)?;
            if n == 0 {
                break;
            }
            got += n;
        }
        drop(f);
        let (mime, cap) = checked(&head[..got], job.expect)?;
        if len > cap {
            return Err(ArtifactError::TooLarge(len, cap / 1024 / 1024));
        }
        let dir = self.artifacts_dir(session_id);
        tokio::fs::create_dir_all(&dir).await.map_err(io)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let target = dir.join(format!("{id}.{}", ext_of(mime)));
        if tokio::fs::rename(path, &target).await.is_err() {
            // Another file system: copied, then the source goes.
            tokio::fs::copy(path, &target).await.map_err(io)?;
            let _ = tokio::fs::remove_file(path).await;
        }
        let artifact = ArtifactRef {
            id: id.clone(),
            kind: job.expect,
            mime: mime.to_string(),
            bytes: len as u64,
            width: None,
            height: None,
            seconds: job.seconds,
            made_by: job.made_by,
            prompt: job.prompt.map(|p| p.chars().take(4000).collect()),
            at: chrono::Local::now().to_rfc3339(),
            name: None,
            aspect: job.aspect.filter(|a| matches!(a.as_str(), "16:9" | "9:16")),
        };
        let json = serde_json::to_vec(&artifact).map_err(|e| ArtifactError::Io(e.to_string()))?;
        if let Err(e) = tokio::fs::write(dir.join(format!("{id}.json")), json).await {
            let _ = tokio::fs::remove_file(&target).await;
            return Err(io(e));
        }
        Ok(artifact)
    }
}
