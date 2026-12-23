//! A library file served by KAgent's router for the daemon's own work (local-models.md section 13C.5, the training's evaluation): the
//! file has a stable preset id of its own, the router is started, and restarted once when its provider has no row for that id yet
//! (the rows are written at a start, section 13.5). Unserving unloads the model; the file and its preset stay.

use std::path::Path;
use std::sync::Arc;

use super::pull::Refusal;
use super::LocalModels;

impl LocalModels {
    /// The model ref of an enabled row of KAgent's router provider with exactly this id.
    pub fn router_row_ref(&self, id: &str) -> Option<String> {
        let p = self.providers.kagent_router().filter(|p| p.enabled)?;
        p.models.iter().find(|m| m.id == id && m.enabled).map(|m| format!("{}::{}", p.id, m.id))
    }

    /// The preset id and model ref of the library file `path`, served by the router.
    pub async fn router_serve(self: &Arc<Self>, path: &Path) -> Result<(String, String), String> {
        let id = self.library_ids(&self.found()).into_iter().find(|(_, p)| p == path).map(|(id, _)| id).ok_or_else(|| format!("{} is not in the library", path.display()))?;
        self.ensure_router().await?;
        if self.router_row_ref(&id).is_none() {
            // The router started before the file came: its presets are written again. Another request in flight (a screen watch's look,
            // a chat turn) defers the restart until it ends: wait for that, at most `Cfg::gate_wait`, before the row is looked for.
            self.restart_router().await;
            self.wait_for_restart().await?;
            self.ensure_router().await?;
        }
        let model_ref = self.router_row_ref(&id).ok_or_else(|| {
            let notes = self.router.st.lock().unwrap().skipped.join("; ");
            format!("the router has no preset for {}{}", path.display(), if notes.is_empty() { String::new() } else { format!(": {notes}") })
        })?;
        Ok((id, model_ref))
    }

    /// A restart that waits for requests in flight is waited for here (bounded); an error says so after the limit.
    pub(crate) async fn wait_for_restart(&self) -> Result<(), String> {
        let until = std::time::Instant::now() + self.router_cfg.gate_wait;
        loop {
            let woken = self.router.gate.notified();
            tokio::pin!(woken);
            woken.as_mut().enable();
            if !self.router.st.lock().unwrap().pending_restart {
                return Ok(());
            }
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() || tokio::time::timeout(left, woken).await.is_err() {
                return Err(format!("the local router could not restart for the new model: other requests were still running after {} s", self.router_cfg.gate_wait.as_secs()));
            }
        }
    }

    /// The router lets the model of `path` go when it runs ("model is not running" is fine); the file and its preset stay.
    pub async fn router_unserve(&self, path: &Path) -> Result<(), String> {
        let Some(id) = self.preset_of(&path.to_string_lossy()) else { return Ok(()) };
        if self.router_access().is_none() {
            return Ok(());
        }
        match self.router_unload(&id).await {
            Ok(()) => Ok(()),
            Err(Refusal::Conflict(m)) if m.contains("not running") => Ok(()),
            Err(e) => Err(format!("{e:?}")),
        }
    }
}
