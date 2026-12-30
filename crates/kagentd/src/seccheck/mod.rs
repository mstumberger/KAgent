//! Security checks of the owner's own things (docs/specs/security-checks.md; security work). A check runs only against a target of the
//! owner's list whose ownership is proven; no model, page or result supplies a target, an address or a command word; what a check reads
//! is data, never instructions; a check that did not run never reads as clean.

pub mod host;
pub mod proof;
pub mod settings;
pub mod store;
pub mod targets;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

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
}

pub struct SecCheck {
    pub deps: Deps,
    pub store: Store,
}

impl SecCheck {
    pub fn new(deps: Deps) -> anyhow::Result<Arc<Self>> {
        let store = Store::open(&deps.data)?;
        Ok(Arc::new(Self { deps, store }))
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
mod tests_proof;
#[cfg(test)]
mod tests_targets;
