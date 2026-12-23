//! The install after the downloads (local-models.md section 13E.7, "Who starts it"): when every archive of one setup (group `llama`)
//! has finished and passed its checksum, the build is installed. Only the owner's apply (part two) creates a download of this group;
//! nothing in part one does. The sizes and SHA-256 come from the pinned table, or for another tag from the release API, read again here.

use std::sync::{Arc, Weak};

use super::install::{self, Layout, Staged, Trust};
use super::{pins, release, Phase, GROUP};
use crate::local_models::download::DownloadRow;
use crate::local_models::router_binary::Owner;
use crate::local_models::LocalModels;

impl LocalModels {
    /// Join the downloads: a finished row of the group `llama` may complete a setup.
    pub fn connect_setup(self: &Arc<Self>) {
        // A crash in the middle of a swap or an unpack left a folder behind: put the old build back, remove the rest.
        install::recover(&self.llama_layout());
        let me: Weak<LocalModels> = Arc::downgrade(self);
        self.set_done_hook(Arc::new(move |row| {
            if let (Some(lm), true) = (me.upgrade(), row.repo == GROUP) {
                tokio::spawn(async move { lm.after_llama_download(row).await });
            }
        }));
    }

    pub(crate) fn llama_layout(&self) -> Layout {
        Layout::new(&self.dirs.data)
    }

    fn set_phase(&self, p: Phase) {
        *self.setup.phase.lock().unwrap() = p;
        self.emit_pulls();
    }

    async fn after_llama_download(self: Arc<Self>, row: DownloadRow) {
        let layout = self.llama_layout();
        let Some((tag, backend, _)) = release::parse_name(&row.file) else { return };
        if std::path::Path::new(&row.dest) != layout.staging().join(&row.file) {
            tracing::warn!("a llama.cpp download outside {} is not installed", layout.staging().display());
            return;
        }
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
        let assets = match pins::pinned(&tag, backend, release::FILES) {
            Some(a) => Ok(a),
            None => release::fetch(&self.llama_files, &tag, backend, release::FILES).await,
        };
        let owner = Owner::of_this_process();
        let trust = Trust { owner: &owner, stop: self.router_cfg.trust_root.as_deref() };
        let done = match assets {
            Ok(assets) => install::install(&layout, &Staged { tag: tag.clone(), backend, assets }, &trust).await.map_err(|f| f.why),
            Err(why) => Err(why),
        };
        match done {
            Ok(b) => {
                tracing::info!("llama.cpp {} ({}) is installed", b.tag, b.backend.id());
                self.set_phase(Phase::Idle);
            }
            Err(why) => {
                tracing::warn!("the llama.cpp setup failed: {why}");
                self.set_phase(Phase::Failed(why));
            }
        }
    }
}
