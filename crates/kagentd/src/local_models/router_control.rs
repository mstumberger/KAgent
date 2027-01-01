//! The owner's controls of KAgent's llama.cpp router (local-models.md section 13.7a): start, stop, restart, and free every model's memory.
//! No tool and no route of `/api/agent/*` reaches them.

use std::sync::Arc;

use serde_json::{json, Value};

use super::pull::{Outcome, Refusal};
use super::router::RState;
use super::router_binary::{self, Binary};
use super::LocalModels;

const BUSY: &str = "a request to a local model is running: wait for it, or stop anyway";

impl LocalModels {
    /// The `systemd-run` that gives a program a scope of its own, when the daemon runs under systemd. It comes through the same trusted
    /// lookup as `llama-server`; without a trusted one the program runs without a scope, as it does when systemd-run is not installed
    /// (local-models.md section 13.1). A test never uses the real wrapper: its rig sets `scoped` to say no (see `Cfg::scoped`).
    pub(crate) fn scope_program(&self) -> Option<std::path::PathBuf> {
        if !(self.router_cfg.scoped)() {
            return None;
        }
        let path = self.router_cfg.path_var.clone().or_else(|| std::env::var_os("PATH"));
        match router_binary::find_binary("systemd-run", None, true, path, &router_binary::Owner::of_this_process(), self.router_cfg.trust_root.as_deref()) {
            Binary::Found(p) => Some(p),
            Binary::Refused { why, .. } => {
                tracing::warn!("a local model server starts without its own scope: {why}");
                None
            }
            Binary::Missing => None,
        }
    }

    /// A file of the running router's list that is gone from the disk (deleted outside KAgent): the list is written again, as after a
    /// delete in the Library. Asked when a page reads the router or the library; no watch runs.
    pub(crate) fn notice_gone_files(self: &Arc<Self>) {
        let gone = {
            let st = self.router.st.lock().unwrap();
            st.state == RState::Running && !st.pending_restart && st.rows.iter().any(|r| !r.path.exists())
        };
        // A folder that is not ready (an unplugged disk) has its own rule: `stop_for_folder`.
        if gone && self.models_root().is_ok() {
            self.presets_changed();
        }
    }

    /// `POST /api/local-models/router/start`: it runs when this returns.
    pub async fn router_start(self: &Arc<Self>) -> Outcome<()> {
        self.ensure_router().await.map(|_| ()).map_err(Refusal::Conflict)
    }

    /// `POST /api/local-models/router/stop {force?}`: every model's memory is free when this returns. Refused while a request is in
    /// flight, unless `force`. The next local request starts the router again.
    pub async fn router_stop(self: &Arc<Self>, force: bool) -> Outcome<()> {
        // Not in the middle of a start.
        let _one = self.router.starting.lock().await;
        {
            let st = self.router.st.lock().unwrap();
            if st.proc.is_none() && st.state != RState::Failed {
                return Err(Refusal::Conflict("the router is not running".into()));
            }
            if st.in_flight > 0 && !force {
                return Err(Refusal::Conflict(BUSY.into()));
            }
        }
        self.stop_router().await;
        Ok(())
    }

    /// `POST /api/local-models/router/restart`: `{waiting}`: true when it waits for the last request in flight. One that does not run is started.
    pub async fn router_restart(self: &Arc<Self>) -> Outcome<Value> {
        if self.router.st.lock().unwrap().state != RState::Running {
            self.router_start().await?;
            return Ok(json!({"waiting": false}));
        }
        self.restart_router().await;
        let st = self.router.st.lock().unwrap();
        match (&st.error, st.state) {
            (Some(why), RState::Failed) => Err(Refusal::Upstream(why.clone())),
            _ => Ok(json!({"waiting": st.pending_restart})),
        }
    }

    /// `POST /api/local-models/router/free`: every model that is loaded or asleep is unloaded, the router stays: `{unloaded, failed}`.
    pub async fn router_free(&self) -> Outcome<Value> {
        if self.router_access().is_none() {
            return Err(Refusal::Conflict("the router is not running: no model of it is in memory".into()));
        }
        if self.router.st.lock().unwrap().in_flight > 0 {
            return Err(Refusal::Conflict("a request to a local model is running: wait for it".into()));
        }
        let (mut unloaded, mut failed) = (Vec::new(), Vec::new());
        for m in self.router_models().await.into_iter().filter(|m| m.status == "loaded" || m.status == "sleeping") {
            match self.router_unload(&m.id).await {
                Ok(()) => unloaded.push(m.id),
                Err(Refusal::Invalid(why) | Refusal::Conflict(why) | Refusal::Missing(why) | Refusal::Upstream(why)) => failed.push(json!({"id": m.id, "why": why})),
            }
        }
        Ok(json!({"unloaded": unloaded, "failed": failed}))
    }
}
