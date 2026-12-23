//! The owner's apply (local-models.md sections 13F.9 and 13F.12): `POST /api/local-models/runtime/setup {planId, routerAtStart}`. It is the
//! ONE place that makes a download of the group `llama`. It names the plan by its id only: the tag is the one the dry run remembered,
//! the backend is chosen again on fresh facts, the sizes and digests are read again, and the id must be the same. It takes
//! `setup.lock`, records the plan the done hook installs (nothing else), and starts the downloads.

use std::sync::Arc;

use serde::Deserialize;

use super::http::SetupClick;
use super::install::Layout;
use super::{release, Finish, Phase, Plan, SetupHost, GROUP};
use crate::local_models::pull::{Outcome, Refusal};
use crate::local_models::LocalModels;

/// The body: nothing but the id of the plan and the owner's tick (an unknown field is refused, not ignored).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyReq {
    pub plan_id: String,
    #[serde(default)]
    pub router_at_start: bool,
}

impl Layout {
    pub fn lock_file(&self) -> std::path::PathBuf {
        self.root.join("setup.lock")
    }
}

/// `setup.lock`, made with `create_new` and holding this process's id. A lock left by this process (a setup that ended without
/// releasing it) or by a process that is gone is taken over; one of a live other process refuses.
pub(super) fn take_lock(layout: &Layout) -> Result<(), String> {
    layout.ensure().map_err(|e| format!("{} could not be made ({e})", layout.root.display()))?;
    let file = layout.lock_file();
    for _ in 0..2 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(mut f) => return std::io::Write::write_all(&mut f, std::process::id().to_string().as_bytes()).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let pid = std::fs::read_to_string(&file).ok().and_then(|t| t.trim().parse::<u32>().ok());
                match pid {
                    Some(p) if p != std::process::id() && std::path::Path::new(&format!("/proc/{p}")).exists() => return Err("another KAgent is setting llama.cpp up".into()),
                    _ => super::unpack::remove_any(&file),
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("the lock of the setup could not be taken".into())
}

pub(super) fn release_lock(layout: &Layout) {
    super::unpack::remove_any(&layout.lock_file());
}

impl LocalModels {
    /// A setup is going: its archives come down or it installs.
    pub(crate) fn setup_busy(&self) -> bool {
        matches!(self.effective_phase(), "downloading" | "installing")
    }

    pub(crate) fn set_phase(&self, p: Phase) {
        *self.setup.phase.lock().unwrap() = p;
        self.emit_pulls();
        self.emit_setup_changed();
    }

    pub(crate) fn emit_setup_changed(&self) {
        let _ = self.events.send(kagent_core::protocol::AgentEvent::LlamaSetupChanged {});
    }

    /// Forget an approved plan that did not start: the lock, the record of it and the phase.
    fn abort_setup(&self, layout: &Layout) {
        *self.setup.plan.lock().unwrap() = None;
        *self.setup.finish.lock().unwrap() = None;
        release_lock(layout);
        self.set_phase(Phase::Idle);
    }

    /// The owner pressed Set up (or Update). Only `http.rs` can make the `SetupClick`.
    pub async fn setup_apply(self: &Arc<Self>, _click: SetupClick, host: Arc<dyn SetupHost>, req: ApplyReq) -> Outcome<()> {
        if self.setup_busy() {
            return Err(Refusal::Conflict("a setup of llama.cpp is already running".into()));
        }
        let tag = self.setup.offers.lock().unwrap().iter().find(|o| o.plan_id == req.plan_id).map(|o| o.tag.clone());
        let Some(tag) = tag else {
            return Err(Refusal::Conflict("that plan is not one KAgent showed: read the plan again, then press the button".into()));
        };
        let c = self.setup_compute(&tag).await?;
        if let Some(stop) = c.stop {
            return Err(Refusal::Conflict(stop));
        }
        if c.plan_id != req.plan_id {
            return Err(Refusal::Conflict("the plan changed since it was shown (the machine or the release): read it again".into()));
        }
        let layout = self.llama_layout();
        take_lock(&layout).map_err(Refusal::Conflict)?;
        *self.setup.plan.lock().unwrap() = Some(Plan { tag: c.tag.clone(), backend: c.backend, sha256s: c.assets.iter().map(|a| a.sha256.clone()).collect() });
        *self.setup.finish.lock().unwrap() = Some(Finish { host, router_at_start: req.router_at_start });
        *self.setup.report.lock().unwrap() = None;
        self.set_phase(Phase::Downloading);
        let mut started = 0;
        for a in &c.assets {
            let dest = layout.staging().join(&a.name);
            // A verified archive a failed proof left in `staging/` needs no new download; its digest is checked again by the install.
            if std::fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_file()) {
                continue;
            }
            let url = release::download_url(&self.files_base(), &c.tag, &a.name);
            if let Err(e) = self.start_url_download(GROUP, &a.name, &url, dest, a.size, &a.sha256).await {
                self.abort_setup(&layout);
                return Err(e);
            }
            started += 1;
        }
        if started == 0 {
            let plan = self.setup.plan.lock().unwrap().clone();
            if let Some(plan) = plan {
                let me = self.clone();
                tokio::spawn(async move { me.run_install(plan).await });
            }
        }
        Ok(())
    }
}
