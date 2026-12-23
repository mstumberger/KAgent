//! `GET /api/local-models/runtime` (local-models.md section 13F.9): the machine as the setup sees it, the choice, the installed build and
//! the llama-servers that are not KAgent's, with the graphics memory each holds. Read only: nothing is started, stopped or sent to a
//! foreign server. The one question about memory is `nvidia-smi --query-compute-apps` through the trusted path (13F.12 condition 5).

use std::path::Path;

use serde_json::{json, Value};

use super::choose::choose;
use super::{install, Phase};
use crate::local_models::router_binary::Binary;
use crate::local_models::LocalModels;

/// The arguments of the question about who holds the cards' memory.
pub const SMI_APPS: [&str; 2] = ["--query-compute-apps=pid,used_memory", "--format=csv,noheader,nounits"];

/// `(pid, MiB)` of every line of `nvidia-smi --query-compute-apps=pid,used_memory --format=csv,noheader,nounits`. A line that is not
/// two numbers is skipped (the text is data).
pub fn parse_compute_apps(out: &str) -> Vec<(u32, u64)> {
    out.lines()
        .filter_map(|l| {
            let (pid, mem) = l.split_once(',')?;
            Some((pid.trim().parse().ok()?, mem.trim().parse().ok()?))
        })
        .collect()
}

/// The parent of a process from its `stat` text: the field after the state, read after the last `)` (the name may hold anything).
pub fn ppid_of_stat(stat: &str) -> Option<u32> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// The memory every foreign server of the view holds together, in MiB (nothing for a server whose memory is not known).
pub fn held_mb(foreign: &[Value]) -> u64 {
    foreign.iter().filter_map(|f| f["vramMb"].as_u64()).sum()
}

/// The memory the process `pid` and its children hold, in MiB.
pub fn vram_of(apps: &[(u32, u64)], pid: u32, ppid: impl Fn(u32) -> Option<u32>) -> u64 {
    apps.iter().filter(|(p, _)| *p == pid || ppid(*p) == Some(pid)).map(|(_, m)| m).sum()
}

fn read_ppid(root: &Path, pid: u32) -> Option<u32> {
    ppid_of_stat(&std::fs::read_to_string(root.join(pid.to_string()).join("stat")).ok()?)
}

impl LocalModels {
    /// The text of the memory question: this machine's when the hardware is probed, a test's fixed text otherwise.
    async fn compute_apps(&self) -> Vec<(u32, u64)> {
        let text = if self.probing() { kagent_core::platform::gpu::nvidia_smi(&SMI_APPS).await } else { self.fixed_setup().and_then(|f| f.compute_apps) };
        text.map(|t| parse_compute_apps(&t)).unwrap_or_default()
    }

    /// The llama-servers that are not KAgent's as the page shows them, each with `vramMb` (the memory it and its children hold, null when
    /// `nvidia-smi` gave no answer), and the unit files. The one place that asks: the view and the dry run use it (13F.9, 13F.12 condition 5).
    pub(crate) async fn foreign_view(&self) -> (Vec<Value>, Vec<super::detect::UnitFile>) {
        let (foreign, units) = self.foreign().await;
        let apps = self.compute_apps().await;
        let root = if self.probing() { Some(std::path::PathBuf::from("/proc")) } else { self.fixed_setup().and_then(|f| f.proc_root) };
        let foreign = foreign
            .iter()
            .map(|f| {
                let mut v = json!(f);
                let mb = vram_of(&apps, f.pid, |p| root.as_deref().and_then(|r| read_ppid(r, p)));
                v["vramMb"] = if apps.is_empty() { Value::Null } else { json!(mb) };
                v
            })
            .collect();
        (foreign, units)
    }

    /// The graphics memory that is free now on every card together, from fresh machine facts (never from a request).
    pub(crate) async fn graphics_free_mb(&self) -> u64 {
        self.machine().await.gpus.iter().map(|g| g.vram_free_mb).sum()
    }

    /// The view of 13F.9.
    pub(crate) async fn runtime_view(&self) -> Value {
        let facts = self.setup_facts().await;
        let (backend, why, stop) = match choose(&facts) {
            Ok(c) => (Some(c.backend), Some(c.why), None),
            Err(s) => (None, None, Some(s)),
        };
        let (foreign, units) = self.foreign_view().await;
        let layout = self.llama_layout();
        let record = install::read_installed(&layout);
        let build = |b: &install::Build| json!({"tag": b.tag, "backend": b.backend, "installedAt": b.installed_at});
        let (active, previous) = match &record {
            Ok(Some(i)) => (Some(build(&i.active)), i.previous.as_ref().map(build)),
            _ => (None, None),
        };
        let (source, used) = match self.llama_lookup() {
            Binary::Found(p) => (Some(self.llama_source(&p)), Some(p.display().to_string())),
            _ => (None, None),
        };
        json!({
            "facts": facts, "backend": backend, "why": why, "stop": stop,
            "active": active, "previous": previous, "recordError": record.err(),
            "source": source, "path": used, "folder": layout.root.display().to_string(),
            "phase": self.effective_phase(), "error": self.setup_error(), "report": self.setup.report.lock().unwrap().clone(),
            "foreign": foreign, "units": units,
        })
    }

    /// `idle`, `downloading`, `installing` or `failed`. A setup whose downloads were all cancelled is idle again.
    pub(crate) fn effective_phase(&self) -> &'static str {
        match &*self.setup.phase.lock().unwrap() {
            Phase::Idle => "idle",
            Phase::Downloading if !self.llama_rows().iter().any(|r| !matches!(r.state, crate::local_models::download::DlState::Failed)) => "idle",
            Phase::Downloading => "downloading",
            Phase::Installing => "installing",
            Phase::Failed(_) => "failed",
        }
    }

    /// Why the last setup failed (scrubbed when it was made), while the phase is `failed`.
    pub(crate) fn setup_error(&self) -> Option<String> {
        match &*self.setup.phase.lock().unwrap() {
            Phase::Failed(why) => Some(why.clone()),
            _ => None,
        }
    }

    pub(crate) fn llama_rows(&self) -> Vec<crate::local_models::download::DownloadRow> {
        self.download_rows().into_iter().filter(|r| r.repo == super::GROUP).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_question_is_parsed_and_summed_over_a_router_and_its_children() {
        // Format of `--query-compute-apps=pid,used_memory --format=csv,noheader,nounits` (from documentation, not recorded here).
        let apps = parse_compute_apps("3143628, 11636\n3143628, 9054\nnot a line\n9999, 5\n,\n");
        assert_eq!(apps, vec![(3143628, 11636), (3143628, 9054), (9999, 5)]);
        let parent = |p: u32| (p == 3143628).then_some(53007);
        assert_eq!(vram_of(&apps, 53007, parent), 11636 + 9054, "the router's child counts for the router");
        assert_eq!(vram_of(&apps, 4242, parent), 0);
        assert_eq!(ppid_of_stat("3143628 (llama (server)) S 53007 53007 0 0"), Some(53007));
    }
}
