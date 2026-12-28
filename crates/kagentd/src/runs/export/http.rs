//! `POST /api/runs/:id/export` (workflows.md section 33.1): the owner's route. The daemon builds the target path; nothing of it comes from
//! the request. No tool and no agent route exports.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::response::Response;
use chrono::{DateTime, Local, Utc};
use serde_json::json;

use super::{build, CleanPath, Scrubbed, Sources};
use crate::paths::Paths;
use crate::runs::http::redacted;
use crate::server::{ApiResult, HttpError};
use crate::AppState;

fn failed(why: impl std::fmt::Display) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the export was not written: {why}"))
}

/// Write the archive to `<home>/Documents/KAgent/runs/<run id>-<date>.tar.gz` (0600), whole or not at all. A folder that a link leads out
/// of the home is refused.
pub(super) fn write(home: &Path, run_id: &str, date: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let folder = home.join("Documents/KAgent/runs");
    std::fs::create_dir_all(&folder)?;
    if !folder.canonicalize()?.starts_with(home.canonicalize()?) {
        return Err(std::io::Error::other(format!("{} leads out of your home folder", folder.display())));
    }
    let path = folder.join(format!("{run_id}-{date}.tar.gz"));
    kagent_core::atomic::write_with(&path, bytes, kagent_core::atomic::Options::PRIVATE_SYNCED)?;
    Ok(path)
}

/// The archive of `entries`, written under `home`; its path, the number of files and its size.
pub(super) fn archive(home: &Path, run_id: &str, now: DateTime<Utc>, entries: Vec<(CleanPath, Scrubbed)>) -> std::io::Result<(PathBuf, usize, usize)> {
    let bytes = super::tar::pack(&entries, u64::try_from(now.timestamp()).unwrap_or(0))?;
    let date = now.with_timezone(&Local).format("%Y-%m-%d").to_string();
    Ok((write(home, run_id, &date, &bytes)?, entries.len(), bytes.len()))
}

pub async fn post(State(st): State<Arc<AppState>>, UrlPath(id): UrlPath<String>) -> ApiResult<Response> {
    let run = st.runs.engine.get(&id).ok_or_else(|| HttpError(StatusCode::NOT_FOUND, "not_found", format!("no run '{id}'")))?;
    let home = dirs::home_dir().ok_or_else(|| failed("there is no home folder"))?;
    let key = std::fs::read_to_string(Paths::resolve().config.join("runs.secret")).map(|k| k.trim().to_string()).ok();
    let now = Utc::now();
    let redact = st.services.redact.read().unwrap().clone();
    let sources = Sources { run_dir: &st.runs.engine.run_folder(&run.id), sessions: st.agent.store(), redact, secrets: key.into_iter().collect(), now };
    let entries = build(&run, sources).await.map_err(failed)?;
    let run_id = run.id.clone();
    let (path, files, bytes) = tokio::task::spawn_blocking(move || archive(&home, &run_id, now, entries)).await.map_err(failed)?.map_err(failed)?;
    Ok(redacted(&st, StatusCode::OK, json!({"path": path.to_string_lossy(), "files": files, "bytes": bytes})))
}
