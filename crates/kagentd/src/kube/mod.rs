//! Kubernetes clusters, read only (docs/specs/kubernetes.md; security work): the owner lists clusters in `settings.kube`, and the `kube` tool
//! reads them through the owner's own kubectl from a fixed table. Off until the owner adds a cluster and switches it on.

pub mod argv;
pub mod copy;
pub mod kubeconfig;
pub mod names;
pub mod redact;
pub mod render;
pub mod run;
pub mod settings;
pub mod table;
pub mod text;
pub mod tool;

use std::sync::Arc;

use crate::web::SettingsCell;
use run::{Finder, Runner};
use settings::KubeSection;

pub struct Kube {
    settings: SettingsCell,
    pub runner: Runner,
}

impl Kube {
    pub fn new(settings: SettingsCell) -> Arc<Self> {
        Self::with_finder(settings, Box::new(kagent_core::platform::kubectl::find))
    }

    /// With another way to find kubectl (a test's fake).
    pub fn with_finder(settings: SettingsCell, find: Finder) -> Arc<Self> {
        Arc::new(Self { settings, runner: Runner::new(find) })
    }

    /// The section as it is now; the defaults (off) before the settings are loaded.
    pub fn config(&self) -> KubeSection {
        self.settings.get().map(|s| s.read().unwrap().kube_config()).unwrap_or_default()
    }
}

/// The group `kube` follows the switch and the list: without both, its tool is neither offered to a model nor run (the agent's group gate).
pub fn gate(agent: &kagent_core::agent::Agent, kube: Arc<Kube>) {
    agent.set_group_gate(tool::GROUP, Arc::new(move || kube.config().active()));
}

/// The token guard's list follows the kubeconfig files of the settings, also while the switch is off (kubernetes.md section 8).
pub fn after_settings(s: &crate::settings::Settings) {
    // A section that cannot be read names none: the guard keeps what it knew.
    if let Ok(section) = s.section::<KubeSection>(settings::KEY) {
        kagent_core::agent::hooks::protect::kube::follow(section.files());
    }
}

#[cfg(test)]
pub mod fake;
#[cfg(test)]
mod argv_tests;
#[cfg(test)]
mod redact_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
pub mod tool_tests;
#[cfg(test)]
mod agent_tests;
