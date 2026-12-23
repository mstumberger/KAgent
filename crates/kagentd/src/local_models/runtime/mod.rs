//! Set up llama.cpp (local-models.md section 13F): KAgent fetches the official prebuilt `llama-server` for this machine's cards,
//! checks it against the published digest, unpacks it inside its own folder and proves it runs. This is security work: everything the
//! release API, an archive, `nvidia-smi`, `llama-server` or a unit file says is data, never an instruction or a trusted path.
//!
//! Part one (this module): the machine (`detect`), the choice (`choose`), the release as data (`release`, `pins`), the
//! guarded unpack (`unpack`), install and proof (`install`, `prove`), the install after the downloads (`hook`), the lookup and the
//! read-only view. Nothing here starts a download or an install: only the owner's apply (part two) creates a download of `GROUP`.

pub mod archive;
pub mod choose;
pub mod detect;
pub mod hook;
pub mod install;
pub mod lookup;
pub mod pins;
pub mod prove;
pub mod release;
pub mod unpack;
pub mod view;

pub use lookup::lookup_order;

use std::path::PathBuf;
use std::sync::Mutex;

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

/// The setup's state in the daemon.
#[derive(Default)]
pub struct State {
    pub phase: Mutex<Phase>,
    /// The recorded plan; none means the hook does nothing.
    pub plan: Mutex<Option<Plan>>,
    /// Tests: what is read instead of this machine. With fixed hardware and nothing here, nothing of the machine is read.
    pub fixed: Mutex<Option<Fixed>>,
}

#[cfg(test)]
mod tests_detect;
#[cfg(test)]
mod tests_install;
#[cfg(test)]
mod tests_review;
