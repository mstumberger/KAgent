//! The store of the panels of an answer: the widgets (widgets.md section 5) and the diagrams (diagrams.md section 4). One folder
//! per session under `<data>/<kind>/<session>/`, a numbered file each, `.count` with the last number, at most 200 per session
//! (then the oldest is overwritten), files 0600, folders 0700, gone with the session and its subagents.

use std::path::{Path, PathBuf};

use axum::http::StatusCode;
use kagent_core::session::SessionStore;

use crate::server::{bad_request, not_found, ApiResult, HttpError};

/// Panels of one kind kept per session: the 201st takes the number of the first.
pub const MAX_PER_SESSION: usize = 200;
/// Notes in a session's folder the number of its last panel.
const COUNT: &str = ".count";

/// A plain session id: 1 to 64 ASCII letters, digits, `-` or `_`. Only such an id ever becomes a folder name, in a tool and on a route.
pub fn plain_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A panel's number, as the route's `:id` and the marker's `<n>`: 1 to 200, no leading zero.
fn number(id: &str) -> Option<usize> {
    if id.is_empty() || id.len() > 3 || id.starts_with('0') || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse::<usize>().ok().filter(|n| (1..=MAX_PER_SESSION).contains(n))
}

/// The panels of every session of one kind.
#[derive(Clone, Debug)]
pub struct Panels {
    root: PathBuf,
    /// The extension of a panel's own file (`html`, `json`).
    ext: &'static str,
}

/// A panel read back: its folder, its number and its bytes.
pub struct Panel {
    pub dir: PathBuf,
    pub n: usize,
    pub bytes: Vec<u8>,
}

impl Panels {
    /// The store under `<data>/<folder>`.
    pub fn new(data: impl Into<PathBuf>, folder: &str, ext: &'static str) -> Self {
        Self { root: data.into().join(folder), ext }
    }

    /// The folder of a session's panels; `None` for an id that is not plain.
    fn dir_of(&self, session: &str) -> Option<PathBuf> {
        plain_id(session).then(|| self.root.join(session))
    }

    /// The number of the next panel: one past the last one, which `COUNT` notes, from 200 back to 1 (so the oldest is
    /// overwritten). A folder without a count continues past its highest panel.
    async fn next_number(&self, dir: &Path) -> anyhow::Result<usize> {
        let last = match tokio::fs::read_to_string(dir.join(COUNT)).await {
            Ok(text) => text.trim().parse::<usize>().unwrap_or(0),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.highest(dir).await?,
            Err(e) => return Err(e.into()),
        };
        Ok(last % MAX_PER_SESSION + 1)
    }

    /// The highest panel number of the folder; 0 for none.
    async fn highest(&self, dir: &Path) -> anyhow::Result<usize> {
        let mut entries = match tokio::fs::read_dir(dir).await {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e.into()),
        };
        let suffix = format!(".{}", self.ext);
        let mut highest = 0usize;
        while let Some(entry) = entries.next_entry().await? {
            let name = entry.file_name();
            if let Some(n) = name.to_string_lossy().strip_suffix(&suffix).and_then(|s| s.parse::<usize>().ok()) {
                highest = highest.max(n);
            }
        }
        Ok(highest)
    }

    /// Saves a panel under the session's next number and answers that number: `beside` are files of the same number with
    /// their own extension, written before the panel. `session` must be plain (`plain_id`), checked here again.
    pub async fn save(&self, session: &str, beside: &[(&str, &[u8])], body: &[u8]) -> anyhow::Result<usize> {
        let dir = self.dir_of(session).ok_or_else(|| anyhow::anyhow!("not a plain session id"))?;
        let n = self.next_number(&dir).await?;
        tokio::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).await?;
        // The count goes first: a panel that fails to write leaves a gap, never a number used twice.
        write_private(&dir.join(COUNT), n.to_string().as_bytes()).await?;
        for (ext, bytes) in beside {
            write_private(&dir.join(format!("{n}.{ext}")), bytes).await?;
        }
        write_private(&dir.join(format!("{n}.{}", self.ext)), body).await?;
        Ok(n)
    }

    /// The panel of a route's `:session` and `:id`: 400 for a session id that is not plain or a number out of range, 404 when
    /// there is no such panel (a link is not followed). `noun` names the panel in the answers.
    pub async fn read(&self, session: &str, id: &str, noun: &str) -> ApiResult<Panel> {
        let dir = self.dir_of(session).ok_or_else(|| bad_request("session id must be a plain id"))?;
        let n = number(id).ok_or_else(|| bad_request(format!("{noun} id must be a number from 1 to {MAX_PER_SESSION}")))?;
        let path = dir.join(format!("{n}.{}", self.ext));
        // A regular file only: a link put in its place is not followed.
        match tokio::fs::symlink_metadata(&path).await {
            Ok(meta) if meta.is_file() => {}
            _ => return Err(not_found(format!("no such {noun}"))),
        }
        let bytes = tokio::fs::read(&path).await.map_err(internal)?;
        Ok(Panel { dir, n, bytes })
    }

    /// The panels of a session go with it. An id that is not plain names no folder here, so nothing outside the store is touched.
    pub async fn remove_session(&self, session: &str) {
        if let Some(dir) = self.dir_of(session) {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
    }

    pub async fn remove_all(&self, sessions: &[String]) {
        for session in sessions {
            self.remove_session(session).await;
        }
    }

    /// A session and the subagents hanging off it: they are deleted together (agents.md section 2), so their panels go together.
    pub async fn family(&self, sessions: &SessionStore, id: &str) -> Vec<String> {
        let mut ids = vec![id.to_string()];
        if let Ok(metas) = sessions.list().await {
            ids.extend(metas.iter().filter(|m| m.parent.as_deref() == Some(id)).map(|m| m.id.clone()));
        }
        ids
    }
}

/// Writes `bytes` to `path` as 0600, through a temporary file and a rename: a reader never sees half a panel, and a file
/// that existed with other rights is replaced whole.
async fn write_private(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    kagent_core::atomic::write_with_async(path, bytes.to_vec(), kagent_core::atomic::Options::PRIVATE).await?;
    Ok(())
}

fn internal(e: std::io::Error) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e}"))
}
