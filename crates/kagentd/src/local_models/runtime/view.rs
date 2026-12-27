//! The read-only fields of `runtimes.llamaServer` (local-models.md section 13F.8): foreign llama-servers and the units that start them.
//! Reading them starts nothing and sends no request.

use serde_json::{json, Map, Value};

use super::choose::choose;
use super::detect::{self, Facts, Foreign, UnitFile};
use super::{install, pins, release, Fixed, Phase};
use crate::local_models::download::MB;
use crate::local_models::{library, Disk, Hardware, LocalModels};

impl LocalModels {
    /// What is read of the machine: this machine's when the hardware is probed, a test's fixed set otherwise (or nothing).
    pub(crate) fn fixed_setup(&self) -> Option<Fixed> {
        self.setup.fixed.lock().unwrap().clone()
    }

    pub(crate) fn probing(&self) -> bool {
        matches!(self.hardware, Hardware::Probe)
    }

    /// The machine for the choice of section 13F.4.
    pub(crate) async fn setup_facts(&self) -> Facts {
        if self.probing() {
            return Facts::probe(&self.machine().await.gpus).await;
        }
        self.fixed_setup().map(|f| f.facts).unwrap_or_default()
    }

    /// What a setup would fetch on this machine: the choice and the pinned archives (section 13F.8). Reads nothing on the network.
    pub(crate) async fn setup_plan(&self) -> Value {
        let facts = self.setup_facts().await;
        let stop_tar = (!facts.tar).then_some("the program `tar` is not installed: install it from your distribution, then press Refresh. KAgent installs nothing.");
        let choice = match choose(&facts) {
            Ok(c) => c,
            Err(why) => return json!({"backend": null, "why": null, "stop": why, "tag": pins::PINNED, "assets": [], "diskNeededMb": null, "diskFreeMb": null}),
        };
        let assets = pins::pinned(pins::PINNED, choice.backend, release::FILES).unwrap_or_default();
        let total: u64 = assets.iter().map(|a| a.size).sum();
        let free = match &self.disk {
            Disk::Fixed(v) => *v,
            Disk::Probe => library::free_mb_at(&self.dirs.data).await,
        };
        let rows: Vec<Value> = assets.iter().map(|a| json!({"name": a.name, "sizeMb": a.size.div_ceil(MB)})).collect();
        json!({"backend": choice.backend, "why": choice.why, "stop": stop_tar, "tag": pins::PINNED, "assets": rows, "diskNeededMb": (total * 3).div_ceil(MB), "diskFreeMb": free})
    }

    /// The llama-servers that are not KAgent's, and the unit files that start one.
    pub(crate) async fn foreign(&self) -> (Vec<Foreign>, Vec<UnitFile>) {
        let presets = self.presets_file();
        let (root, dirs) = if self.probing() {
            (Some(std::path::PathBuf::from("/proc")), detect::unit_dirs(self.dirs.home.as_deref()))
        } else {
            let f = self.fixed_setup().unwrap_or_default();
            (f.proc_root, f.unit_dirs)
        };
        tokio::task::spawn_blocking(move || {
            let foreign = root.map(|r| detect::foreign_servers(&r, &presets)).unwrap_or_default();
            let units = detect::llama_units(&dirs, &foreign);
            (foreign, units)
        })
        .await
        .unwrap_or_default()
    }

    /// `available`, `yours`, `foreign`, `units` and `setup` of `runtimes.llamaServer`; `found`: a llama-server is found (then no plan is made).
    pub(crate) async fn setup_fields(&self, found: bool) -> Map<String, Value> {
        let (foreign, units) = self.foreign().await;
        let plan = if found { Value::Null } else { self.setup_plan().await };
        let mut out = Map::new();
        let yours = super::yours::yours(&foreign, &units, &self.providers);
        out.insert("available".into(), json!(super::yours::available(found, &yours)));
        out.insert("yours".into(), yours);
        out.insert("foreign".into(), json!(foreign));
        out.insert("units".into(), json!(units));
        let phase = self.effective_phase();
        let error = match self.setup.phase.lock().unwrap().clone() {
            Phase::Failed(why) => Some(why),
            Phase::Idle => self.installed_error(),
            _ => None,
        };
        let build = install::read_installed(&self.llama_layout()).ok().flatten().map(|i| json!({"tag": i.active.tag, "backend": i.active.backend}));
        let report = self.setup.report.lock().unwrap().clone();
        out.insert("setup".into(), json!({"phase": phase, "error": error, "build": build, "plan": plan, "report": report}));
        out
    }
}
