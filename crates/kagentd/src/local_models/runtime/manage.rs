//! Rollback and remove (local-models.md sections 13F.9 and 13F.12 condition 4), the owner's clicks. Both stop KAgent's OWN router first
//! (the router this daemon started, never another program's) and never touch a foreign llama-server, a PATH binary, the owner's unit or
//! the owner's models: remove deletes only pieces under `<data>/llama/`, each without following a link.

use std::sync::Arc;

use serde_json::{json, Value};

use super::http::SetupClick;
use super::install::{check_build, read_installed, write_installed, Installed, Trust};
use super::{prove, release, unpack, Phase};
use crate::local_models::pull::{Outcome, Refusal};
use crate::local_models::router_binary::{Binary, Owner};
use crate::local_models::LocalModels;

impl LocalModels {
    /// Go back to the previous build: its folder is checked (the trust walk and the tree rule) and proven (`--version`) while the router
    /// still runs; then the router stops, the record is swapped atomically, the build that became active is checked again, and the router
    /// starts again when it ran before.
    pub async fn setup_rollback(self: &Arc<Self>, _click: SetupClick) -> Outcome<Value> {
        if self.setup_busy() {
            return Err(Refusal::Conflict("a setup of llama.cpp is running: wait for it".into()));
        }
        let layout = self.llama_layout();
        let rec = read_installed(&layout).map_err(Refusal::Conflict)?.ok_or_else(|| Refusal::Missing("KAgent has set no build of llama.cpp up".into()))?;
        let Some(prev) = rec.previous.clone() else {
            return Err(Refusal::Conflict("there is no earlier build to go back to".into()));
        };
        let dir = layout.build_dir(&prev.tag, prev.backend).ok_or_else(|| Refusal::Conflict("the earlier build is not a llama.cpp tag".into()))?;
        let owner = Owner::of_this_process();
        let trust = Trust { owner: &owner, stop: self.router_cfg.trust_root.as_deref() };
        let bin = match check_build(&dir, &trust) {
            Binary::Found(b) => b,
            Binary::Refused { why, .. } => return Err(Refusal::Conflict(why)),
            Binary::Missing => return Err(Refusal::Conflict("the earlier build is gone".into())),
        };
        let n = release::tag_number(&prev.tag).ok_or_else(|| Refusal::Conflict("the earlier build is not a llama.cpp tag".into()))?;
        prove::prove(&bin, n, prev.backend).await.map_err(|why| Refusal::Conflict(kagent_core::secrets::scrub(&why)))?;
        let had_router = self.router_access().is_some();
        self.stop_router().await;
        let swapped = Installed { active: prev.clone(), previous: Some(rec.active.clone()) };
        write_installed(&layout, &swapped).map_err(|e| Refusal::Conflict(format!("the record of the build could not be written ({e})")))?;
        // The build that became active is looked at once more before anything starts it.
        if let Binary::Refused { why, .. } = check_build(&dir, &trust) {
            let _ = write_installed(&layout, &rec);
            return Err(Refusal::Conflict(why));
        }
        if had_router {
            if let Err(e) = self.ensure_router().await {
                tracing::warn!("the router did not start after the rollback: {e}");
            }
        }
        self.emit_setup_changed();
        Ok(json!({"active": {"tag": prev.tag, "backend": prev.backend}, "previous": {"tag": rec.active.tag, "backend": rec.active.backend}}))
    }

    /// Remove what KAgent set up: its router stops, then `builds/`, `staging/` and `installed.json` under `<data>/llama/` go, each
    /// removed without following a link. The folder itself must not be a link.
    pub async fn setup_remove(self: &Arc<Self>, _click: SetupClick) -> Outcome<()> {
        if self.setup_busy() {
            return Err(Refusal::Conflict("a setup of llama.cpp is running: wait for it".into()));
        }
        let layout = self.llama_layout();
        if std::fs::symlink_metadata(&layout.root).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(Refusal::Conflict(format!("{} is a link: nothing in it was removed", layout.root.display())));
        }
        self.stop_router().await;
        for p in [layout.builds(), layout.staging(), layout.installed_file(), layout.root.join("installed.json.tmp")] {
            unpack::remove_any(&p);
        }
        *self.setup.report.lock().unwrap() = None;
        *self.setup.plan.lock().unwrap() = None;
        *self.setup.finish.lock().unwrap() = None;
        self.set_phase(Phase::Idle);
        Ok(())
    }
}
