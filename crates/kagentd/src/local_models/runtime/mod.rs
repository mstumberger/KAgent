//! Set up llama.cpp (local-models.md section 13F): KAgent fetches the official prebuilt `llama-server` for this machine's cards,
//! checks it against the published digest, unpacks it inside its own folder and proves it runs. This is security work: everything the
//! release API, an archive, `nvidia-smi`, `llama-server` or a unit file says is data, never an instruction or a trusted path.
//!
//! Part one (this module): the machine (`detect`), the choice (`choose`), the release as data (`release`, `pins`), the
//! guarded unpack (`unpack`), install and proof (`install`, `prove`), the install after the downloads (`hook`), the lookup and the
//! read-only view. Nothing here starts a download or an install: only the owner's apply (part two) creates a download of `GROUP`.

pub mod apply;
pub mod archive;
pub mod choose;
pub mod detect;
pub mod finish;
pub mod hook;
pub mod http;
pub mod install;
pub mod lookup;
pub mod machine;
pub mod manage;
pub mod pins;
pub mod plan;
pub mod prove;
pub mod release;
pub mod strata;
pub mod strata_control;
pub mod unpack;
pub mod view;
pub mod yours;

pub use lookup::lookup_order;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use detect::Facts;
use serde::{Deserialize, Serialize};

/// The group of the setup's downloads on the Local models page.
pub const GROUP: &str = "llama";

/// The kind of build (section 13F.4); `id` names it in a folder, the record and the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backend {
    #[serde(rename = "cpu")]
    Cpu,
    #[serde(rename = "vulkan")]
    Vulkan,
    #[serde(rename = "cuda-12.8")]
    Cuda128,
    #[serde(rename = "cuda-13.5")]
    Cuda135,
}

impl Backend {
    pub const ALL: [Backend; 4] = [Backend::Cpu, Backend::Vulkan, Backend::Cuda128, Backend::Cuda135];

    pub fn id(self) -> &'static str {
        match self {
            Backend::Cpu => "cpu",
            Backend::Vulkan => "vulkan",
            Backend::Cuda128 => "cuda-12.8",
            Backend::Cuda135 => "cuda-13.5",
        }
    }

    /// The part of the archive's name after `bin-ubuntu-` (facts 1a).
    pub fn kind(self) -> &'static str {
        match self {
            Backend::Cpu => "x64",
            Backend::Vulkan => "vulkan-x64",
            Backend::Cuda128 => "cuda-12.8-x64",
            Backend::Cuda135 => "cuda-13.5-x64",
        }
    }

    /// The CUDA version of the build's runtime archive, for a CUDA build.
    pub fn cuda_label(self) -> Option<&'static str> {
        match self {
            Backend::Cuda128 => Some("12.8"),
            Backend::Cuda135 => Some("13.5"),
            _ => None,
        }
    }

    /// The name `--list-devices` gives a device of this build (`CUDA0`, `Vulkan0`); the CPU build needs none.
    pub fn device_prefix(self) -> Option<&'static str> {
        match self {
            Backend::Cpu => None,
            Backend::Vulkan => Some("Vulkan"),
            Backend::Cuda128 | Backend::Cuda135 => Some("CUDA"),
        }
    }
}

/// What the setup is doing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// The owner approved a plan and the archives come down (they are rows of the group on the page's list).
    Downloading,
    Installing,
    Failed(String),
}

/// Tests: the machine and the folders read instead of this machine's.
#[derive(Debug, Clone, Default)]
pub struct Fixed {
    pub facts: Facts,
    /// A made-up `/proc`.
    pub proc_root: Option<PathBuf>,
    pub unit_dirs: Vec<(PathBuf, &'static str)>,
    /// The text `nvidia-smi --query-compute-apps` would print (13F.9), instead of asking this machine.
    pub compute_apps: Option<String>,
}

/// The plan the owner approved, recorded for the downloads' done hook (section 13F.7, "Who starts it"): the hook installs only what this
/// names. Part one never fills it (no route creates a download of the group); part two's `POST .../runtime/setup` records it under
/// `setup.lock` and the hook empties it when the install ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub tag: String,
    pub backend: Backend,
    pub sha256s: Vec<String>,
}

/// A dry run the owner was shown: `plan_id` is the hash of what it said, `tag` the build it named. The apply carries only the id, so
/// the tag comes from here and never from the request (13F.12 condition 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub plan_id: String,
    pub tag: String,
}

/// What the end of an approved setup does for the owner (13F.9): `host` writes the one setting the owner ticked.
pub struct Finish {
    pub host: Arc<dyn SetupHost>,
    pub router_at_start: bool,
}

/// What the daemon lends the setup: the owner's settings path.
#[async_trait::async_trait]
pub trait SetupHost: Send + Sync {
    /// `models.routerAtStart` on, through the owner's settings path (a protected key).
    async fn set_router_at_start(&self) -> Result<(), String>;
}

/// The setup's state in the daemon.
#[derive(Default)]
pub struct State {
    pub phase: Mutex<Phase>,
    /// The recorded plan; none means the hook does nothing.
    pub plan: Mutex<Option<Plan>>,
    /// The last dry runs (at most 8): the only way an apply names a tag.
    pub offers: Mutex<Vec<Offer>>,
    /// Set by the apply, used once by the end of the install.
    pub finish: Mutex<Option<Finish>>,
    /// What the last setup did after the install: the router start and the load test (13F.9).
    pub report: Mutex<Option<serde_json::Value>>,
    /// An apply is going between its first check and the moment the downloads (or the install) show as running: one at a time.
    pub applying: Mutex<bool>,
    /// Strata's start, restart or add that runs, or the last one (section 13H.2).
    pub strata: Mutex<Option<strata_control::Op>>,
    /// Tests: where the release's files are, instead of `github.com`.
    pub files_base: Mutex<Option<String>>,
    /// Tests: what is read instead of this machine. With fixed hardware and nothing here, nothing of the machine is read.
    pub fixed: Mutex<Option<Fixed>>,
}

#[cfg(test)]
mod tests_apply;
#[cfg(test)]
mod tests_callers;
#[cfg(test)]
mod tests_detect;
#[cfg(test)]
mod tests_graphics;
#[cfg(test)]
mod tests_guards;
#[cfg(test)]
mod tests_install;
#[cfg(test)]
mod tests_lock;
#[cfg(test)]
mod tests_manage;
#[cfg(test)]
mod tests_review;
#[cfg(test)]
mod tests_start;
#[cfg(test)]
mod tests_strata;
#[cfg(test)]
mod tests_strata_control;
#[cfg(test)]
mod tests_yours;
