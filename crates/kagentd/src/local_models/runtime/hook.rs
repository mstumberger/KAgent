//! The install after the downloads (local-models.md section 13F.7, "Who starts it"): when every archive of one setup (group `llama`)
//! has finished and passed its checksum, the build is installed. Only the owner's apply (part two) creates a download of this group;
//! nothing in part one does. The sizes and SHA-256 come from the pinned table, or for another tag from the release API, read again here.

use std::sync::{Arc, Weak};

use super::install::{self, Layout, Staged, Trust};
use super::{release, Phase, Plan, GROUP};
use crate::local_models::download::DownloadRow;
use crate::local_models::router_binary::Owner;
use crate::local_models::LocalModels;

/// Whether a finished row is one of a llama.cpp setup (the group `llama`); any other kind of row is not this hook's.
pub(super) fn is_llama_row(row: &DownloadRow) -> bool {
    row.repo == GROUP
}

impl LocalModels {
    /// Join the downloads: a finished row of the group `llama` may complete a setup. Changes nothing on disk (`recover_setup` does, once the
    /// daemon owns its port).
    pub fn connect_setup(self: &Arc<Self>) {
        let me: Weak<LocalModels> = Arc::downgrade(self);
        self.set_done_hook(Arc::new(move |row| {
            if let (Some(lm), true) = (me.upgrade(), is_llama_row(&row)) {
                tokio::spawn(async move { lm.after_llama_download(row).await });
            }
        }));
    }

    /// After the daemon has bound its port (`server::serve`, as `recover_migrations`): a crash in the middle of a swap or an unpack left a
    /// folder behind: the old build is put back, the rest is removed, and a lock a crash left goes. A second daemon on the same data folder
    /// that cannot bind never gets here; and a lock held by another LIVE process (its pid and start time) means that process is installing:
    /// nothing is touched then.
    pub fn recover_setup(&self) {
        let layout = self.llama_layout();
        if super::apply::lock_held_elsewhere(&layout) {
            tracing::warn!("the llama.cpp setup lock is held by another running process: nothing is recovered");
            return;
        }
        install::recover(&layout);
        super::apply::release_lock(&layout);
    }

    pub(crate) fn llama_layout(&self) -> Layout {
        Layout::new(&self.dirs.data)
    }

    /// A finished row installs only when it belongs to the recorded plan (`Plan`): its tag, its backend and its SHA-256 are the plan's,
    /// and its file is in `staging/`. Anything else does nothing.
    pub(super) async fn after_llama_download(self: Arc<Self>, row: DownloadRow) {
        let layout = self.llama_layout();
        let Some((tag, backend, _)) = release::parse_name(&row.file) else { return };
        let plan = match self.setup.plan.lock().unwrap().clone() {
            Some(p) if p.tag == tag && p.backend == backend && p.sha256s.contains(&row.sha256) => p,
            _ => {
                tracing::warn!("a finished llama.cpp download is not part of an approved setup: nothing is installed");
                return;
            }
        };
        if std::path::Path::new(&row.dest) != layout.staging().join(&row.file) {
            tracing::warn!("a llama.cpp download outside {} is not installed", layout.staging().display());
            return;
        }
        self.run_install(plan).await;
    }

    /// The install of the approved plan, when every archive of it is in `staging/`: the release read again must be what the owner
    /// approved; KAgent's own router stops before a build in place is replaced (13F.12 condition 4); the install; then the end of the
    /// setup (`finish.rs`). The plan is used once.
    pub(super) async fn run_install(self: Arc<Self>, plan: Plan) {
        let layout = self.llama_layout();
        let (tag, backend) = (plan.tag.clone(), plan.backend);
        // Every archive of the setup is there (each one passed its checksum before it was put in place).
        if install::staged_files(&layout, &tag, backend).is_none() {
            return;
        }
        {
            let mut phase = self.setup.phase.lock().unwrap();
            if matches!(*phase, Phase::Installing) {
                return;
            }
            *phase = Phase::Installing;
        }
        self.emit_pulls();
        self.emit_setup_changed();
        let assets = self.setup_assets(&tag, backend).await.map(|(a, _)| a);
        // The plan is used once; what the release says now must be what the owner approved.
        *self.setup.plan.lock().unwrap() = None;
        let finish = self.setup.finish.lock().unwrap().take();
        let assets = assets.and_then(|a| if a.iter().map(|x| x.sha256.clone()).eq(plan.sha256s.iter().cloned()) { Ok(a) } else { Err("the release is not the one the plan showed: nothing was installed".to_string()) });
        let owner = Owner::of_this_process();
        let trust = Trust { owner: &owner, stop: self.router_cfg.trust_root.as_deref() };
        let had_router = self.router_access().is_some();
        let done = match assets {
            Ok(assets) => {
                // A build is in place, or a router runs a program found on PATH: it stops before the install, so that the end of the setup starts
                // it again from the NEW build (the files of a running program are not swapped under it, and the report speaks of this build).
                if had_router || install::read_installed(&layout).ok().flatten().is_some() {
                    self.stop_router().await;
                }
                install::install(&layout, &Staged { tag: tag.clone(), backend, assets }, &trust).await.map_err(|f| f.why)
            }
            Err(why) => Err(why),
        };
        match done {
            Ok(b) => {
                tracing::info!("llama.cpp {} ({}) is installed", b.tag, b.backend.id());
                let report = self.finish_setup(&b, had_router, finish).await;
                *self.setup.report.lock().unwrap() = Some(report);
                self.set_phase(Phase::Idle);
            }
            Err(why) => {
                tracing::warn!("the llama.cpp setup failed: {why}");
                // The old build is still in place (the swap rolls back): its router comes back.
                if had_router && self.router_access().is_none() {
                    let _ = self.ensure_router().await;
                }
                self.set_phase(Phase::Failed(kagent_core::secrets::scrub(&why)));
            }
        }
        super::apply::release_lock(&layout);
    }
}
