//! Set up llama.cpp (local-models.md section 13E): KAgent fetches the official prebuilt `llama-server` for this machine's cards,
//! checks it against the published digest, unpacks it inside its own folder and proves it runs. This is security work: everything the
//! release API, an archive, `nvidia-smi`, `llama-server` or a unit file says is data, never an instruction or a trusted path.
//!
//! Part one (this module): the machine (`detect`), the read-only view. Nothing here starts a download or an install.

pub mod detect;
pub mod view;

use std::path::PathBuf;
use std::sync::Mutex;

/// Tests: the machine and the folders read instead of this machine's.
#[derive(Debug, Clone, Default)]
pub struct Fixed {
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
