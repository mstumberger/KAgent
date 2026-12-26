//! The owner's change of the models folder (models-folder.md section 8): the checks before a save of `models.dir`, what a change does
//! (the pin of the new folder, the router stops and starts again from the new folder), and the routes of the Library card. Only the
//! owner's page reaches them: the `settings` tool refuses the key (`settings_tool/keys.rs`) and an agent token gets 403 on every `/api`
//! route (`server::guard_api`).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::fsperm::Owner;
use kagent_core::models_folder::{ModelsRoot, Pin};
use serde_json::{json, Value};

use super::http::http_error;
use super::pull::{Outcome, Refusal};
use super::LocalModels;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

/// The folder a patch of the settings asks for, when it names `models.dir` and it is not the one now.
pub fn asked_dir(patch: &Value, now: &str) -> Option<String> {
    let dir = patch.get("models")?.get("dir")?.as_str()?;
    (dir.trim() != now.trim()).then(|| dir.to_string())
}

impl LocalModels {
    /// Why the folder may not change now: something that writes into it or reads from it runs.
    pub(crate) fn folder_busy(&self) -> Option<&'static str> {
        let rows = self.download_rows();
        if rows.iter().any(|r| !matches!(r.state, super::download::DlState::Failed)) {
            return Some("a download is going or waiting (this includes speech and OCR files): finish or stop the downloads first");
        }
        if self.migrations.active.lock().unwrap().is_some() {
            return Some("a migration is going: wait for it to end");
        }
        if self.moves.active.lock().unwrap().is_some() {
            return Some("a Move of the models is going: wait for it to end");
        }
        None
    }

    /// The checks before a save that changes `models.dir` to `dir` (nothing is changed or made): nothing busy, the text and the value
    /// allowed, and the folder EXISTS, is a folder and passes the trust rule. KAgent never makes a folder the owner typed: on an
    /// unmounted disk that would make it on the wrong disk. Only the default `~/models` may be missing (it is made at the first write).
    pub(crate) fn check_folder_change(&self, dir: &str) -> Outcome<()> {
        if let Some(why) = self.folder_busy() {
            return Err(Refusal::Conflict(why.into()));
        }
        let mut cfg = self.settings.read().unwrap().models_config();
        cfg.dir = dir.to_string();
        cfg.validate_shape().map_err(|e| Refusal::Invalid(e.to_string()))?;
        let path = cfg.resolve(self.home().as_deref());
        // A refused value is refused with its reason, here as everywhere (`first_sight` checks it too).
        if let Some(why) = kagent_core::models_folder::refuse::refused(&path, &self.refused_places()) {
            return Err(Refusal::Invalid(format!("dir {why}")));
        }
        if let Some(why) = self.nested_with_now(&path) {
            return Err(Refusal::Invalid(format!("dir {why}")));
        }
        if cfg.is_default() && std::fs::symlink_metadata(&path).is_err() && path.parent().is_some_and(|h| h.is_dir()) {
            return Ok(());
        }
        ModelsRoot::first_sight(&path, &Owner::of_this_process(), &self.refused_places()).map(|_| ()).map_err(|u| Refusal::Invalid(format!("choose a folder that exists: {u}")))
    }

    /// A new folder nested with the one in use (which becomes the previous one): inside its `kagent/`, or holding it. The Move would then
    /// walk the new folder's own files as the previous folder's and move them into themselves (fix round S3). By real paths.
    fn nested_with_now(&self, new: &std::path::Path) -> Option<String> {
        let now = Pin::load(&self.pin_file())?.real;
        let new_real = std::fs::canonicalize(new).unwrap_or_else(|_| new.to_path_buf());
        if new_real.starts_with(now.join(kagent_core::models_folder::scan::OWN)) {
            return Some(format!("{} is inside the kagent folder of the models folder in use ({}): choose a folder outside it", new.display(), now.display()));
        }
        if now.starts_with(&new_real) {
            return Some(format!("{} holds the models folder in use ({}): choose a folder beside it, not above it", new.display(), now.display()));
        }
        None
    }

    /// After the new folder was saved: it is pinned, the router stops (its models unload; the presets are written from the new folder at
    /// the next start) and starts again at once when `routerAtStart` is set and the folder is ready.
    pub(crate) async fn after_folder_change(self: &Arc<Self>) {
        self.moves.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst); // the pages read the plan again
        self.keep_previous_pin();
        let _ = self.models_root(); // the first sight of the new path pins it
        self.stop_router().await;
        self.start_again_if_asked().await;
    }

    /// The pin of the folder before the change is kept as `root.json.previous`, so the Move can offer its files (models-folder.md section
    /// 8). Only a pin of another folder is kept: the pin of the folder now (no change) is not.
    fn keep_previous_pin(&self) {
        let now = self.models_dir();
        let Some(old) = Pin::load(&self.pin_file()).filter(|p| p.path != now) else { return };
        if let Err(e) = old.save(&self.previous_pin_file()) {
            tracing::warn!("the previous models folder could not be recorded: {e}");
        }
    }

    pub(crate) async fn start_again_if_asked(self: &Arc<Self>) {
        if self.settings.read().unwrap().models_config().router_at_start && self.llama_binary().is_some() && self.models_root().is_ok() {
            if let Err(e) = self.ensure_router().await {
                tracing::warn!("the llama.cpp router did not start from the new models folder: {e}");
            }
        }
    }

    /// `POST /api/local-models/folder/repin`: the owner's confirm that the folder that is there now (another disk at the same path) is
    /// the one to use. It is pinned as it is.
    pub(crate) async fn repin_folder(self: &Arc<Self>) -> Outcome<()> {
        if let Some(why) = self.folder_busy() {
            return Err(Refusal::Conflict(why.into()));
        }
        // A setting that does not read is never replaced by the default folder: the repin refuses with the settings error (fix round E).
        let path = self.models_section().map_err(|u| Refusal::Conflict(u.to_string()))?.resolve(self.home().as_deref());
        let (root, mut pin) = ModelsRoot::first_sight(&path, &Owner::of_this_process(), &self.refused_places()).map_err(|u| Refusal::Conflict(u.to_string()))?;
        // The owner's confirm: the folder there now gets its mark (or keeps the one it has), so a later disk at the path is told apart.
        pin.marker = Some(root.mark().map_err(|r| Refusal::Conflict(r.to_string()))?);
        pin.save(&self.pin_file()).map_err(|e| Refusal::Upstream(format!("the pin could not be saved ({e})")))?;
        self.stop_router().await;
        self.start_again_if_asked().await;
        Ok(())
    }

    /// `GET /api/local-models/folder`.
    pub(crate) async fn folder_view(&self) -> Value {
        let path = self.models_dir();
        let free = self.models_free_mb().await;
        match self.models_root() {
            Ok(_) => json!({"path": path, "state": "ready", "message": null, "freeMb": free}),
            Err(u) => json!({"path": path, "state": u.state(), "message": u.to_string(), "freeMb": null}),
        }
    }
}

/// The checks of the owner's save that need the whole daemon (a training run, an OCR install): called by `apply_quiet` before the patch.
pub async fn precheck(st: &Arc<AppState>, dir: &str) -> Result<(), HttpError> {
    if let Some(why) = super::move_root::http::daemon_busy(st) {
        return Err(HttpError(StatusCode::CONFLICT, "conflict", why));
    }
    st.local_models.check_folder_change(dir).map_err(http_error)
}

/// `GET /api/local-models/folder`: `{path, state: ready|missing|changed|unsafe, message, freeMb}`.
pub async fn state(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(st.local_models.folder_view().await)).into_response())
}

/// `POST /api/local-models/folder {path}`: the owner's change, through the one way to change settings (so every check and every effect
/// of a save runs). Answers the new state.
pub async fn change(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let path = body.get("path").and_then(Value::as_str).ok_or_else(|| bad_request("path required: the models folder, absolute or starting with ~/"))?;
    crate::settings_apply::apply(&st, json!({"models": {"dir": path}})).await?;
    Ok((StatusCode::OK, Json(st.local_models.folder_view().await)).into_response())
}

/// `POST /api/local-models/folder/repin {confirm: true}`: use the folder that is there now.
pub async fn repin(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    if body.get("confirm") != Some(&Value::Bool(true)) {
        return Err(bad_request("confirm required: true, after the owner has seen which folder is there now"));
    }
    st.local_models.repin_folder().await.map_err(http_error)?;
    Ok((StatusCode::OK, Json(st.local_models.folder_view().await)).into_response())
}
