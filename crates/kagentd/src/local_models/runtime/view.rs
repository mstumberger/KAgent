//! The read-only fields of `runtimes.llamaServer` (local-models.md section 13E.8): foreign llama-servers and the units that start them.
//! Reading them starts nothing and sends no request.

use serde_json::{json, Map, Value};

use super::detect::{self, Foreign, UnitFile};
use super::Fixed;
use crate::local_models::{Hardware, LocalModels};

impl LocalModels {
    /// What is read of the machine: this machine's when the hardware is probed, a test's fixed set otherwise (or nothing).
    fn fixed_setup(&self) -> Option<Fixed> {
        self.setup.fixed.lock().unwrap().clone()
    }

    fn probing(&self) -> bool {
        matches!(self.hardware, Hardware::Probe)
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

    /// `foreign` and `units` of `runtimes.llamaServer`.
    pub(crate) async fn setup_fields(&self) -> Map<String, Value> {
        let (foreign, units) = self.foreign().await;
        let mut out = Map::new();
        out.insert("foreign".into(), json!(foreign));
        out.insert("units".into(), json!(units));
        out
    }
}
