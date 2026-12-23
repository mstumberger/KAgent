//! Set up llama.cpp (local-models.md section 13E): KAgent fetches the official prebuilt `llama-server` for this machine's cards,
//! checks it against the published digest, unpacks it inside its own folder and proves it runs. This is security work: everything the
//! release API, an archive, `nvidia-smi`, `llama-server` or a unit file says is data, never an instruction or a trusted path.
//!
//! Part one (this module): the machine (`detect`), the choice (`choose`), the release as data (`release`, `pins`), the
//! guarded unpack (`unpack`), the read-only view.
//! Nothing here starts a download or an install.

pub mod choose;
pub mod detect;
pub mod pins;
pub mod release;
pub mod unpack;
pub mod view;

use std::path::PathBuf;
use std::sync::Mutex;

use detect::Facts;
use serde::{Deserialize, Serialize};

/// The group of the setup's downloads on the Local models page.
pub const GROUP: &str = "llama";

/// The kind of build (section 13E.4); `id` names it in a folder, the record and the page.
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
}

/// Tests: the machine and the folders read instead of this machine's.
#[derive(Debug, Clone, Default)]
pub struct Fixed {
    pub facts: Facts,
    /// A made-up `/proc`.
    pub proc_root: Option<PathBuf>,
    pub unit_dirs: Vec<(PathBuf, &'static str)>,
}

/// The setup's state in the daemon.
#[derive(Default)]
pub struct State {
    /// Tests: what is read instead of this machine. With fixed hardware and nothing here, nothing of the machine is read.
    pub fixed: Mutex<Option<Fixed>>,
}

#[cfg(test)]
mod tests_detect;
