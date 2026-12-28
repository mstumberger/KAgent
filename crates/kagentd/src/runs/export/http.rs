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
use crate::runs::http::{redacted, Redactor};
use crate::server::{ApiResult, HttpError};
use crate::AppState;

fn failed(why: impl std::fmt::Display) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the export was not written: {why}"))
}

/// The protections an export does not go without: the daemon's redactor, and the key that signs the pins. A key file that is not there
/// is accepted only for a run without pins.
pub(super) fn guards(config: &Path, pinned: bool, redact: Option<Redactor>) -> Result<(Vec<String>, Redactor), String> {
    let redact = redact.ok_or("the daemon's redactor is not ready")?;
    let path = config.join("runs.secret");
    let key = match std::fs::read_to_string(&path) {
        Ok(key) => Some(key.trim().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !pinned => None,
        Err(e) => return Err(format!("the key of the runs ({}) cannot be read, so it could not be kept out: {e}", path.display())),
    };
    Ok((key.into_iter().collect(), redact))
}

/// Write the archive to `<home>/Documents/KAgent/runs/<run id>-<date>.tar.gz` (0600), whole or not at all. A folder that a link leads out
/// of the home is refused.
pub(super) fn write(home: &Path, run_id: &str, date: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    // The id becomes part of a file name.
    if run_id.is_empty() || !run_id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) {
        return Err(std::io::Error::other("the run's id is not a file name"));
    }
    let folder = home.join("Documents/KAgent/runs");
    let real_home = home.canonicalize()?;
    let inside = |at: &Path| match at.canonicalize()?.starts_with(&real_home) {
        true => Ok(()),
        false => Err(std::io::Error::other(format!("{} leads out of your home folder", folder.display()))),
    };
    // Before anything is created: the deepest folder on the way that exists is inside the home.
    inside(folder.ancestors().find(|a| a.symlink_metadata().is_ok()).unwrap_or(home))?;
    std::fs::create_dir_all(&folder)?;
    inside(&folder)?;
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
    let now = Utc::now();
    let redact = st.services.redact.read().unwrap().clone();
    let (secrets, redact) = guards(&Paths::resolve().config, run.pins.is_some(), redact).map_err(failed)?;
    let project = std::path::PathBuf::from(&run.project);
    let identity = tokio::task::spawn_blocking(move || super::identity::Identity::read(&project)).await.map_err(failed)?;
    // The scrub of up to 64 MiB is work of its own thread, not of the runtime's.
    let (state, runtime) = (st.clone(), tokio::runtime::Handle::current());
    let (entries, run) = tokio::task::spawn_blocking(move || {
        let sources = Sources { run_dir: &state.runs.engine.run_folder(&run.id), sessions: state.agent.store(), redact: Some(redact), secrets, identity, now };
        let entries = runtime.block_on(build(&run, sources));
        (entries, run)
    })
    .await
    .map_err(failed)?;
    let entries = entries.map_err(failed)?;
    let run_id = run.id.clone();
    let (path, files, bytes) = tokio::task::spawn_blocking(move || archive(&home, &run_id, now, entries)).await.map_err(failed)?.map_err(failed)?;
    Ok(redacted(&st, StatusCode::OK, json!({"path": path.to_string_lossy(), "files": files, "bytes": bytes})))
}
