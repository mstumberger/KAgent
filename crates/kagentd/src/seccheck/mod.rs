//! Security checks of the owner's own things (docs/specs/security-checks.md; security work). A check runs only against a target of the
//! owner's list whose ownership is proven; no model, page or result supplies a target, an address or a command word; what a check reads
//! is data, never instructions; a check that did not run never reads as clean.

pub mod checks;
pub mod evidence;
pub mod findings;
pub mod git;
pub mod host;
pub mod http;
pub mod proof;
pub mod report;
pub mod runs;
pub mod selftest;
pub mod settings;
pub mod store;
pub mod store_runs;
pub mod targets;
pub mod tool;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use tokio_util::sync::CancellationToken;

use axum::http::StatusCode;

use crate::settings::Settings;
use crate::web::guard::Resolver;
use proof::Fetcher;
use settings::SeccheckSection;
use store::Store;

/// Why a request of the list, a run or a finding is refused: a code of api.md section 36 and one plain sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
}

impl Refusal {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    pub fn status(&self) -> StatusCode {
        match self.code {
            "bad_target" | "bad_state" | "unknown_check" | "wrong_kind" => StatusCode::BAD_REQUEST,
            "not_found" => StatusCode::NOT_FOUND,
            "audit_failed" | "evidence_mismatch" | "internal" => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::CONFLICT,
        }
    }
}

/// An error of the store or of the disk, as a refusal.
pub fn internal(e: impl std::fmt::Display) -> Refusal {
    Refusal::new("internal", format!("the security check store failed: {e}"))
}

/// The most one check may take.
pub const CHECK_LIMIT_MS: u64 = 120_000;

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// What the daemon gives the module; a test gives fakes.
pub struct Deps {
    pub settings: Arc<RwLock<Settings>>,
    pub settings_path: PathBuf,
    /// `<data>/seccheck`.
    pub data: PathBuf,
    /// The home folder: a repository lies inside it.
    pub home: PathBuf,
    pub resolver: Arc<dyn Resolver>,
    pub fetcher: Arc<dyn Fetcher>,
    pub clock: Clock,
    pub audit: Arc<dyn runs::Auditor>,
}

pub struct SecCheck {
    pub deps: Deps,
    pub store: Store,
    /// The one run of a target: target -> (run id, its Stop).
    running: Mutex<HashMap<String, (String, CancellationToken)>>,
    /// The most a check may take, in ms (section 7); a test makes it small.
    pub limit_ms: AtomicU64,
}

impl SecCheck {
    pub fn new(deps: Deps) -> anyhow::Result<Arc<Self>> {
        let store = Store::open(&deps.data)?;
        // Nothing runs when the daemon starts: what was open has failed. Then what is old goes.
        store.close_open_runs((deps.clock)())?;
        let sec = Arc::new(Self { deps, store, running: Mutex::default(), limit_ms: AtomicU64::new(CHECK_LIMIT_MS) });
        sec.sweep();
        Ok(sec)
    }

    fn running(&self) -> MutexGuard<'_, HashMap<String, (String, CancellationToken)>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn now(&self) -> i64 {
        (self.deps.clock)()
    }

    /// The section as it is now; one that cannot be read counts as off.
    pub fn config(&self) -> SeccheckSection {
        self.deps.settings.read().unwrap().seccheck_config()
    }
}

#[cfg(test)]
pub mod test_rig;
#[cfg(test)]
mod tests_access;
#[cfg(test)]
mod tests_proof;
#[cfg(test)]
mod tests_runs;
#[cfg(test)]
mod tests_sec_access;
#[cfg(test)]
mod tests_sec_runs;
#[cfg(test)]
mod tests_targets;
#[cfg(test)]
mod tests_tool;
