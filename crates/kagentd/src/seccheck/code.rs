//! What the checks of a repository's code share (security-checks.md section 16.1): the sandbox, the limits, the blocking thread that
//! ends with the check, and what a tracked file can turn out to be (`beneath.rs` opens it). Nothing of the repository is run.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::sandbox::{Cached, Probe};
use sha2::{Digest, Sha256};

use super::checks::Outcome;

/// Where the checks ask whether there is a sandbox; a test gives a fake.
#[async_trait]
pub trait SandboxProbe: Send + Sync {
    async fn probe(&self) -> Probe;
}

#[async_trait]
impl SandboxProbe for Cached {
    async fn probe(&self) -> Probe {
        self.get().await
    }
}

/// Said of the three checks of section 16 when nothing can run (section 16.1).
pub const NO_SANDBOX: &str = "no sandbox on this system";

/// Said of the two checks for secrets when the store's key is not one.
pub const KEY_DAMAGED: &str = "the fingerprint key is damaged";

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Tracked files of one repository.
    pub files: usize,
    /// Bytes of one file that are read.
    pub file: u64,
    /// Bytes of patch text of the history.
    pub patch: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { files: 20_000, file: 1024 * 1024, patch: 200 * 1024 * 1024 }
    }
}

/// What the code checks are given.
#[derive(Clone)]
pub struct CodeEnv {
    pub sandbox: Arc<dyn SandboxProbe>,
    /// `prlimit` of this machine; without it git is not started.
    pub prlimit: Option<PathBuf>,
    /// The key of the fingerprints (section 16.2). Without it no secret is looked for: another key would make every old finding read
    /// `fixed`, and a known one would give the values away.
    pub key: Option<[u8; 32]>,
    pub limits: Limits,
}

impl CodeEnv {
    pub fn fingerprint_key(&self) -> Result<[u8; 32], Outcome> {
        self.key.ok_or_else(|| Outcome::Failed(KEY_DAMAGED.into()))
    }
}

/// HMAC-SHA-256 (RFC 2104).
pub fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |x: u8| block.map(|b| b ^ x);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(data).finalize();
    Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize().into()
}

/// Set when the check is given up (its time, Stop): a loop on a blocking thread looks and ends.
#[derive(Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn flag(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }
}

/// Said by a loop that ends because the check was given up.
pub const STOPPED: &str = "stopped";

/// `Err` once the check is given up.
pub fn go_on(stop: &AtomicBool) -> Result<(), &'static str> {
    match stop.load(Ordering::SeqCst) {
        true => Err(STOPPED),
        false => Ok(()),
    }
}

/// `work` on a blocking thread, with the flag that is set when the caller is dropped (Stop, the time of the check): the async side
/// always goes on, whatever the repository holds.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce(&AtomicBool) -> Result<T, &'static str> + Send + 'static) -> Result<T, Outcome> {
    let cancel = Cancel::default();
    let stop = cancel.flag();
    let done = tokio::task::spawn_blocking(move || work(&stop)).await;
    done.map_err(|_| Outcome::Failed("the files could not be read".into()))?.map_err(|why| Outcome::Failed(why.into()))
}

impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// What one tracked name gave.
pub enum Looked {
    Text(String),
    Binary,
    Large,
    /// A link, a submodule, a pipe, or a name whose real path leads out of the repository.
    NotAFile,
    Gone,
    Unreadable,
}

/// What the reading of a tree did not read, for the note of a run (counts only).
#[derive(Debug, Default)]
pub struct Skipped {
    pub read: usize,
    pub binary: usize,
    pub large: usize,
    pub not_files: usize,
    pub gone: usize,
    /// The binary and the too large ones by their path.
    pub unread: Vec<Vec<u8>>,
}

impl Skipped {
    pub fn note(&self) -> String {
        let mut out = format!("{} files read", self.read);
        let parts = [(self.binary, "binary"), (self.large, "over 1 MiB"), (self.not_files, "not regular files"), (self.gone, "gone")];
        let not: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
        if !not.is_empty() {
            out.push_str(&format!("; not read: {}", not.join(", ")));
        }
        out
    }
}
