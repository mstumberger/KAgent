//! The Disk page's routes (docs/specs/health.md section 7): the file systems, the usage scan of the home folder (start, progress,
//! cancel) and "Open in the file manager". Nothing here deletes a file: the cleanup is the health feature's (`health fix`).

use std::path::PathBuf;

use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::health::{self, usage_state};
use serde::Deserialize;
use serde_json::json;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn problem(status: axum::http::StatusCode, code: &str, message: String) -> Response {
    (status, Json(json!({"error": {"code": code, "message": message}}))).into_response()
}

/// `GET /api/disk`: the file systems (one `df`) and the state of the scan.
pub async fn get() -> Response {
    let ctx = kagent_core::tool::ToolContext::standalone(std::time::Duration::from_secs(20), 512_000);
    let fs = health::disk::collect_filesystems(&health::collect::ExecRunner::new(&ctx)).await;
    Json(json!({"home": home(), "filesystems": fs.value, "unavailable": fs.unavailable, "scan": usage_state::status()})).into_response()
}

/// `GET /api/disk/scan`: the progress or the result, cheap enough to poll every second.
pub async fn get_scan() -> Response {
    Json(usage_state::status()).into_response()
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScanBody {
    pub path: Option<String>,
    pub depth: Option<usize>,
}

/// `POST /api/disk/scan {path?, depth?}`: starts the scan on its own niced thread and answers at once.
pub async fn post_scan(body: Option<Json<ScanBody>>) -> Response {
    let b = body.map(|j| j.0).unwrap_or_default();
    if b.depth.is_some_and(|d| !(1..=4).contains(&d)) {
        return problem(axum::http::StatusCode::BAD_REQUEST, "invalid_input", "depth is 1 to 4".into());
    }
    match usage_state::start(b.path.as_deref(), b.depth.unwrap_or(3), &home(), true) {
        Ok(root) => (axum::http::StatusCode::ACCEPTED, Json(json!({"started": true, "root": root}))).into_response(),
        Err(e) if e.contains("already running") => problem(axum::http::StatusCode::CONFLICT, "conflict", e),
        Err(e) => problem(axum::http::StatusCode::BAD_REQUEST, "invalid_input", e),
    }
}

/// `DELETE /api/disk/scan`: stop a running scan; the partial result is kept.
pub async fn delete_scan() -> Response {
    usage_state::cancel();
    Json(usage_state::status()).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenBody {
    pub path: String,
}

/// The folder to open: under the home, and a folder (a file's folder when the path is a file).
pub fn folder_to_open(path: &str, home: &std::path::Path) -> Result<PathBuf, String> {
    let p = std::path::Path::new(path).canonicalize().map_err(|e| format!("{path}: {e}"))?;
    let p = if p.is_dir() { p } else { p.parent().map(PathBuf::from).ok_or("no folder")? };
    health::usage::resolve_root(p.to_str(), home)
}

/// `POST /api/disk/open {path}`: the file manager, on a folder under the home.
pub async fn post_open(Json(b): Json<OpenBody>) -> Response {
    match folder_to_open(&b.path, &home()) {
        Ok(dir) => {
            let spawned = kagent_core::footprint::std_command("xdg-open").arg(&dir).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
            match spawned {
                Ok(mut child) => {
                    // Reap it when it ends; the file manager outlives this call.
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    Json(json!({"opened": dir})).into_response()
                }
                Err(e) => problem(axum::http::StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("xdg-open could not start: {e}")),
            }
        }
        Err(e) => problem(axum::http::StatusCode::BAD_REQUEST, "invalid_input", e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_folder_under_the_home_is_opened() {
        let home = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("d")).unwrap();
        std::fs::write(home.path().join("d/f.txt"), "x").unwrap();
        let hc = home.path().canonicalize().unwrap();
        assert_eq!(folder_to_open(hc.join("d").to_str().unwrap(), home.path()).unwrap(), hc.join("d"));
        assert_eq!(folder_to_open(hc.join("d/f.txt").to_str().unwrap(), home.path()).unwrap(), hc.join("d"), "a file opens its folder");
        assert!(folder_to_open(other.path().to_str().unwrap(), home.path()).is_err());
        assert!(folder_to_open("/etc/passwd", home.path()).is_err());
        assert!(folder_to_open(hc.join("nope").to_str().unwrap(), home.path()).is_err());
    }

    #[test]
    fn the_scan_body_refuses_unknown_fields() {
        assert!(serde_json::from_str::<ScanBody>(r#"{"path":"/x","depth":2}"#).is_ok());
        assert!(serde_json::from_str::<ScanBody>(r#"{"path":"/x","delete":true}"#).is_err());
    }
}
