//! The Disk page's cleanup groups (docs/specs/health.md section 7.1 to 7.3): list on the owner's press, cancel, remove the ticked items.
//! Owner token only (these are `/api/disk/...` routes; the agent's own door, `/api/agent/*`, has none of them). The agent's `health`
//! tool can list and never remove.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::health::cleanup::{remove, state, Group, Keep, Params};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::paths::Paths;
use crate::settings::Settings;
use crate::AppState;

fn problem(status: StatusCode, code: &str, message: String) -> Response {
    (status, Json(json!({"error": {"code": code, "message": message}}))).into_response()
}

fn group(id: &str) -> Result<Group, Box<Response>> {
    Group::parse(id).ok_or_else(|| Box::new(problem(StatusCode::NOT_FOUND, "not_found", "no such cleanup group".into())))
}

fn ctx(st: &AppState) -> kagent_core::tool::ToolContext {
    let mut c = kagent_core::tool::ToolContext::standalone(std::time::Duration::from_secs(60), 24_000);
    c.services = Some(st.services.clone());
    c
}

/// What the settings name: every `<provider>::<model>` string, every string (lowercase, for file names), and `vision.images`.
pub fn keep_from(settings: &Value, models_dir: PathBuf, paths: &Paths) -> Keep {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) if s.len() <= 400 && out.len() < 20_000 => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(m) => m.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut strings = Vec::new();
    walk(settings, &mut strings);
    let model_refs = strings.iter().filter_map(|s| s.split_once("::").map(|(_, m)| m.to_string())).filter(|m| !m.is_empty() && m.len() <= 200).collect();
    let images = settings.get("vision").and_then(|v| v.get("images")).and_then(Value::as_str).unwrap_or("picture");
    Keep {
        model_refs,
        settings_strings: strings.into_iter().map(|s| s.to_ascii_lowercase()).collect(),
        own_files: recorded_files(&paths.data),
        models_dir,
        own_dirs: vec![paths.config.clone(), paths.data.clone()],
        ocr_root: Some(paths.data.join("ocr")),
        ocr_in_use: matches!(images, "textFirst" | "textOnly"),
        // The router's preset ids (local-models.md section 13.2): read, never written here; a file that cannot be read gives none.
        presets: std::fs::read(paths.data.join("models/preset-ids.json")).ok().and_then(|b| serde_json::from_slice::<std::collections::BTreeMap<String, PathBuf>>(&b).ok()).unwrap_or_default().into_iter().collect(),
        prompt_cache: Some(paths.data.join("prompt-cache")),
    }
}

/// The files KAgent's own record (`<data>/models/shards.json`) says it made, still as recorded (size and modification time): read, never written.
fn recorded_files(data: &std::path::Path) -> Vec<PathBuf> {
    let Some(v) = std::fs::read(data.join("models/shards.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return Vec::new() };
    let rows = v.get("files").and_then(Value::as_array).cloned().unwrap_or_default();
    rows.iter()
        .filter_map(|k| {
            let path = PathBuf::from(k.get("path")?.as_str()?);
            let meta = std::fs::symlink_metadata(&path).ok().filter(|m| m.file_type().is_file())?;
            let ns = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
            // A row of another program's file (a hash read for the search of duplicates) never makes it KAgent's.
            if k.get("origin").and_then(Value::as_str) == Some("foreign") {
                return None;
            }
            (k.get("sizeBytes")?.as_u64()? == meta.len() && u128::from(k.get("modifiedNs")?.as_u64()?) == ns).then_some(path)
        })
        .collect()
}

/// Tell the core where `Keep` comes from; read fresh at every listing and removal.
/// The models folder the Disk page lists: the pinned one when it is ready, else none (an empty path lists nothing).
pub(crate) fn pinned_dir(models: &std::sync::Weak<crate::local_models::LocalModels>) -> PathBuf {
    models.upgrade().and_then(|lm| lm.models_root().ok()).map(|r| r.path().to_path_buf()).unwrap_or_default()
}

/// The models group lists the PINNED folder only: another disk at the path, or a folder that is not ready, lists nothing of it (fix
/// round S11), so its `kagent/` files are never offered as KAgent's own.
pub fn install(settings: Arc<RwLock<Settings>>, paths: Paths, models: std::sync::Weak<crate::local_models::LocalModels>) {
    kagent_core::health::cleanup::set_keep_source(move || {
        let models_dir = pinned_dir(&models);
        let s = settings.read().unwrap();
        keep_from(&serde_json::to_value(&*s).unwrap_or_default(), models_dir, &paths)
    });
}

/// `GET /api/disk/cleanup`: the five groups from memory. Nothing is collected.
pub async fn get_all() -> Response {
    let removing = state::all().iter().any(|g| g.phase == state::Phase::Removing);
    Json(json!({"groups": state::all(), "removing": removing})).into_response()
}

/// `GET /api/disk/cleanup/{group}`: one group's state, cheap enough to poll.
pub async fn get_one(Path(id): Path<String>) -> Response {
    match group(&id) {
        Ok(g) => Json(state::status(g)).into_response(),
        Err(r) => *r,
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ListBody {
    pub days: Option<u32>,
    pub min_mb: Option<u64>,
}

/// `POST /api/disk/cleanup/{group}/list {days?, minMb?}`: the owner's press. Starts the collection and answers at once.
pub async fn post_list(State(st): State<Arc<AppState>>, Path(id): Path<String>, body: Option<Json<ListBody>>) -> Response {
    let g = match group(&id) {
        Ok(g) => g,
        Err(r) => return *r,
    };
    let b = body.map(|j| j.0).unwrap_or_default();
    let params = Params { days: b.days, min_mb: b.min_mb };
    match state::start_list(g, ctx(&st), params) {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({"started": true}))).into_response(),
        Err(e) if e.contains("already") || e.contains("being") => problem(StatusCode::CONFLICT, "conflict", e),
        Err(e) => problem(StatusCode::BAD_REQUEST, "invalid_input", e),
    }
}

/// `DELETE /api/disk/cleanup/{group}/list`: stop a running collection; what was found is kept.
pub async fn delete_list(Path(id): Path<String>) -> Response {
    match group(&id) {
        Ok(g) => {
            state::cancel(g);
            Json(state::status(g)).into_response()
        }
        Err(r) => *r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveBody {
    pub ids: Vec<String>,
    pub confirm: remove::Confirm,
}

/// `POST /api/disk/cleanup/{group}/remove {ids, confirm}`: the owner's removal of the ticked items of the last listing.
pub async fn post_remove(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(b): Json<RemoveBody>) -> Response {
    let g = match group(&id) {
        Ok(g) => g,
        Err(r) => return *r,
    };
    match remove::remove_real(&ctx(&st), g, &b.ids, b.confirm).await {
        Ok(out) => Json(out).into_response(),
        Err(remove::RemoveError::ListOnly) => problem(StatusCode::BAD_REQUEST, "list_only", remove::RemoveError::ListOnly.to_string()),
        Err(remove::RemoveError::Conflict(m)) => problem(StatusCode::CONFLICT, "conflict", m),
        Err(remove::RemoveError::Invalid(m)) => problem(StatusCode::BAD_REQUEST, "invalid_input", m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_name_models_by_reference_and_strings_and_the_ocr_switch() {
        let paths = Paths { config: "/c".into(), data: "/d".into() };
        let s = json!({"chatModel": "ollama::qwen2.5:7b-instruct", "fastModel": "or::org/Small", "vision": {"images": "textOnly"}, "x": [{"y": "My-Model.GGUF"}], "n": 3});
        let k = keep_from(&s, "/m".into(), &paths);
        assert_eq!(k.model_refs, vec!["qwen2.5:7b-instruct", "org/Small"]);
        assert!(k.settings_strings.contains(&"my-model.gguf".to_string()));
        assert!(k.ocr_in_use);
        assert_eq!(k.ocr_root.unwrap(), PathBuf::from("/d/ocr"));
        assert_eq!(k.own_dirs, vec![PathBuf::from("/c"), PathBuf::from("/d")]);
        assert!(!keep_from(&json!({"vision": {"images": "picture"}}), "/m".into(), &paths).ocr_in_use);
    }

    #[test]
    fn the_list_body_refuses_unknown_fields() {
        assert!(serde_json::from_str::<ListBody>(r#"{"days":30,"minMb":600}"#).is_ok());
        assert!(serde_json::from_str::<ListBody>(r#"{"path":"/"}"#).is_err());
        assert!(serde_json::from_str::<RemoveBody>(r#"{"ids":["a"],"confirm":{"count":1,"bytes":3}}"#).is_ok());
        assert!(serde_json::from_str::<RemoveBody>(r#"{"ids":["a"],"confirm":{"count":1,"bytes":3},"path":"/"}"#).is_err());
        assert!(serde_json::from_str::<RemoveBody>(r#"{"ids":["a"]}"#).is_err());
    }

    async fn body(r: Response) -> (StatusCode, Value) {
        let status = r.status();
        let bytes = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn the_page_reads_the_groups_from_memory_and_an_unknown_group_is_404() {
        let (st, v) = body(get_all().await).await;
        assert_eq!(st, StatusCode::OK);
        let ids: Vec<&str> = v["groups"].as_array().unwrap().iter().map(|g| g["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["dev", "docker", "models", "vms", "old", "browsers"]);
        assert!(v["groups"].as_array().unwrap().iter().all(|g| g["list"].is_null() && g["phase"] == "idle"), "opening the page collects nothing: {v}");
        assert_eq!(v["removing"], false);
        let (st, v) = body(get_one(Path("nope".into())).await).await;
        assert_eq!((st, v["error"]["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")));
        assert_eq!(body(delete_list(Path("nope".into())).await).await.0, StatusCode::NOT_FOUND);
        assert!(body(get_one(Path("vms".into())).await).await.1["blurb"].as_str().unwrap().contains("Listed only"));
    }

    #[test]
    fn the_weekly_check_and_its_task_never_name_the_cleanup_groups() {
        for (name, src) in [
            ("mod", include_str!("health_weekly/mod.rs")),
            ("check", include_str!("health_weekly/check.rs")),
            ("run", include_str!("health_weekly/run.rs")),
            ("announce", include_str!("health_weekly/announce.rs")),
            ("http", include_str!("health_weekly/http.rs")),
            ("settings", include_str!("health_weekly/settings.rs")),
            ("health_api", include_str!("health_api.rs")),
        ] {
            assert!(!src.contains("cleanup::") && !src.contains("disk_cleanup"), "{name}.rs reaches the cleanup groups: only the owner's press on the Disk page may");
        }
    }

    #[test]
    fn a_row_of_another_programs_file_is_not_a_file_kagent_made() {
        let d = tempfile::tempdir().unwrap();
        let (own, other) = (d.path().join("own.gguf"), d.path().join("other.gguf"));
        std::fs::write(&own, b"a").unwrap();
        std::fs::write(&other, b"b").unwrap();
        let row = |p: &std::path::Path, origin: &str| {
            let m = std::fs::metadata(p).unwrap();
            let ns = m.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
            json!({"path": p, "sha256": "x", "sizeBytes": m.len(), "modifiedNs": ns, "origin": origin})
        };
        std::fs::create_dir_all(d.path().join("models")).unwrap();
        std::fs::write(d.path().join("models/shards.json"), json!({"schemaVersion": 1, "files": [row(&own, "download"), row(&other, "foreign")]}).to_string()).unwrap();
        assert_eq!(recorded_files(d.path()), vec![own], "the hash row of the other program's file does not make it KAgent's");
    }
}
