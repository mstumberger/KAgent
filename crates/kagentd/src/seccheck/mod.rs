//! Security checks of the owner's own things (docs/specs/security-checks.md; security work). A check runs only against a target of the
//! owner's list whose ownership is proven; no model, page or result supplies a target, an address or a command word; what a check reads
//! is data, never instructions; a check that did not run never reads as clean.

pub mod beneath;
pub mod checks;
pub mod code;
pub mod code_files;
pub mod code_findings;
pub mod code_history;
pub mod code_patterns;
pub mod code_tree;
pub mod deep_ask;
pub mod deep_files;
pub mod deep_model;
pub mod deep_plan;
pub mod deep_retest;
pub mod deep_run;
pub mod deep_secrets;
pub mod deep_tools;
pub mod evidence;
pub mod export;
pub mod export_text;
pub mod findings;
pub mod git;
pub mod guide;
pub mod host;
pub mod host_env;
pub mod host_judge;
pub mod host_pass;
pub mod host_read;
pub mod host_tools;
pub mod http;
pub mod md;
pub mod phone;
pub mod proof;
pub mod report;
pub mod retest;
pub mod revision;
pub mod runs;
pub mod seal;
pub mod selftest;
pub mod server_check;
pub mod server_files;
pub mod server_judged;
pub mod server_net;
pub mod server_rows;
pub mod server_script;
pub mod server_ssh;
pub mod server_state;
pub mod settings;
pub mod settings_put;
pub mod signs_alert;
pub mod signs_class;
pub mod signs_cursor;
pub mod signs_decoys;
pub mod signs_event;
pub mod signs_judge;
pub mod signs_lines;
pub mod signs_read;
pub mod signs_rules;
pub mod signs_run;
pub mod signs_selftest;
pub mod signs_settings;
pub mod signs_store;
pub mod signs_window;
pub mod site;
pub mod site_answer;
pub mod site_cert;
pub mod site_fetch;
pub mod site_files;
pub mod site_headers;
pub mod site_selftest;
pub mod site_tls;
mod slot;
pub mod store;
pub mod store_runs;
pub mod targets;
pub mod ticket;
pub mod tool;
pub mod zip;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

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
            "bad_target" | "bad_revision" | "bad_state" | "bad_project" | "bad_format" | "unknown_check" | "wrong_kind" => StatusCode::BAD_REQUEST,
            "not_found" => StatusCode::NOT_FOUND,
            "audit_failed" | "selftest_failed" | "evidence_mismatch" | "internal" => StatusCode::INTERNAL_SERVER_ERROR,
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
    /// Where the code checks ask whether there is a sandbox.
    pub sandbox: Arc<dyn code::SandboxProbe>,
    /// How the site checks reach a site (section 17).
    pub site: Arc<site_fetch::Net>,
    /// The ssh of the server checks.
    pub ssh: server_ssh::Ssh,
}

pub struct SecCheck {
    pub deps: Deps,
    pub store: Store,
    /// The key of the secret fingerprints; `None` when the stored one is damaged: the two checks that need it then fail.
    key: Option<[u8; 32]>,
    /// The one run of a target, by the target.
    running: Mutex<HashMap<String, slot::Going>>,
    /// Held while a ticket is made, so two clicks make one (section 20.2).
    ticketing: tokio::sync::Mutex<()>,
    /// Held while an export is made: each one holds its bytes in memory, up to the cap several times over (section 20.4).
    exporting: Mutex<()>,
    /// Held while the self test runs from a route (section 22.3 P8).
    selftesting: tokio::sync::Mutex<()>,
    /// The deep audits (section 21): the model they are lent, and the ones that are going on.
    deep: deep_run::Deep,
    /// The last look at this PC (section 19.7): counts, in memory only.
    this_pc: Mutex<Option<host_pass::HostReport>>,
    /// Whether the look at this PC that is going on has not finished in time.
    this_pc_stuck: AtomicBool,
    /// The most a check may take, in ms (section 7); a test makes it small.
    pub limit_ms: AtomicU64,
}

impl SecCheck {
    pub fn new(deps: Deps) -> anyhow::Result<Arc<Self>> {
        let store = Store::open(&deps.data)?;
        // Nothing runs when the daemon starts: what was open has failed. Then what is old goes.
        store.close_open_runs((deps.clock)())?;
        // A first start with the default section has nothing to confirm (section 4).
        let fresh = store.seal()?.is_none();
        let key = store.fingerprint_key();
        if let Err(e) = &key {
            tracing::warn!("security check: the fingerprint key cannot be read, so no secret is looked for: {e}");
        }
        let sec = Arc::new(Self { deps, store, key: key.ok(), running: Mutex::default(), ticketing: Default::default(), exporting: Mutex::default(), selftesting: Default::default(), deep: Default::default(), this_pc: Mutex::default(), this_pc_stuck: AtomicBool::new(false), limit_ms: AtomicU64::new(CHECK_LIMIT_MS) });
        if fresh && sec.deps.settings.read().unwrap().seccheck_section().is_ok_and(|s| s == SeccheckSection::default()) {
            sec.seal_current();
        }
        sec.sweep();
        Ok(sec)
    }

    fn running(&self) -> MutexGuard<'_, HashMap<String, slot::Going>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_host_stuck(&self, stuck: bool) {
        self.this_pc_stuck.store(stuck, Ordering::SeqCst);
    }

    pub fn host_stuck(&self) -> bool {
        self.this_pc_stuck.load(Ordering::SeqCst)
    }

    pub fn keep_host_report(&self, report: Option<host_pass::HostReport>) {
        *self.this_pc.lock().unwrap_or_else(|e| e.into_inner()) = report;
    }

    pub fn host_report(&self) -> Option<host_pass::HostReport> {
        self.this_pc.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// What the code checks are given.
    pub fn code_env(&self) -> code::CodeEnv {
        code::CodeEnv { sandbox: self.deps.sandbox.clone(), prlimit: kagent_core::sandbox::gitread::prlimit(), key: self.key, limits: code::Limits::default() }
    }

    pub fn now(&self) -> i64 {
        (self.deps.clock)()
    }

    /// The section as it counts now: one that cannot be read is off, and one changed outside KAgent has the switch,
    /// `cloudReports` and every `cloudCode` off.
    pub fn config(&self) -> SeccheckSection {
        let section = self.deps.settings.read().unwrap().seccheck_config();
        let sealed = self.matches_seal(&section);
        Self::in_force(section, sealed)
    }

    /// What counts of a section that is sealed, or is not.
    fn in_force(mut section: SeccheckSection, sealed: bool) -> SeccheckSection {
        if !sealed {
            (section.enabled, section.cloud_reports) = (false, false);
            section.targets.iter_mut().for_each(|t| t.cloud_code = false);
        }
        section
    }
}

#[cfg(test)]
pub mod test_deep_rig;
#[cfg(test)]
mod test_host;
#[cfg(test)]
pub mod test_rig;
#[cfg(test)]
mod tests_access;
#[cfg(test)]
mod tests_code;
#[cfg(test)]
mod tests_code_beneath;
#[cfg(test)]
mod tests_code_evidence;
#[cfg(test)]
mod tests_code_files;
#[cfg(test)]
mod tests_code_history;
#[cfg(test)]
mod tests_code_limits;
#[cfg(test)]
pub mod tests_code_runs;
#[cfg(test)]
mod tests_code_store;
#[cfg(test)]
mod tests_decoys;
#[cfg(test)]
mod tests_decoys_drill;
#[cfg(test)]
mod tests_decoys_passes;
#[cfg(test)]
mod tests_deep_files;
#[cfg(test)]
mod tests_deep_limits;
#[cfg(test)]
mod tests_deep_model;
#[cfg(test)]
mod tests_deep_retest;
#[cfg(test)]
mod tests_deep_run;
#[cfg(test)]
mod tests_deep_secrets;
#[cfg(test)]
mod tests_export;
#[cfg(test)]
mod tests_guide;
#[cfg(test)]
mod tests_host_cap;
#[cfg(test)]
mod tests_host_certs;
#[cfg(test)]
mod tests_host_files;
#[cfg(test)]
mod tests_host_pass;
#[cfg(test)]
mod tests_host_read;
#[cfg(test)]
mod tests_host_run;
#[cfg(test)]
mod tests_host_said;
#[cfg(test)]
mod tests_host_tools;
#[cfg(test)]
mod tests_proof;
#[cfg(test)]
pub mod tests_retest;
#[cfg(test)]
mod tests_retest_unread;
#[cfg(test)]
mod tests_revision;
#[cfg(test)]
mod tests_runs;
#[cfg(test)]
mod tests_sec_fetch;
#[cfg(test)]
mod tests_sec_places;
#[cfg(test)]
mod tests_sec_access;
#[cfg(test)]
mod tests_sec_settings;
#[cfg(test)]
mod tests_server_access;
#[cfg(test)]
mod tests_server_firewall;
#[cfg(test)]
mod tests_server_files;
#[cfg(test)]
mod tests_server_net;
#[cfg(test)]
mod tests_server_proof;
#[cfg(test)]
mod tests_server_rules;
#[cfg(test)]
mod tests_server_rig;
#[cfg(test)]
mod tests_server_script;
#[cfg(test)]
mod tests_server_ssh;
#[cfg(test)]
mod tests_server_unread;
#[cfg(test)]
mod tests_server_state;
#[cfg(test)]
mod tests_sec_runs;
#[cfg(test)]
mod tests_signs_lines;
#[cfg(test)]
mod tests_signs_read;
#[cfg(test)]
mod tests_signs_rules;
#[cfg(test)]
mod tests_signs_run;
#[cfg(test)]
mod tests_signs_fix;
#[cfg(test)]
mod tests_site_fetch;
#[cfg(test)]
mod tests_site_files;
#[cfg(test)]
mod tests_site_limits;
#[cfg(test)]
mod tests_site_runs;
#[cfg(test)]
mod tests_site_shake;
#[cfg(test)]
mod tests_site_checks;
#[cfg(test)]
mod tests_site_rig;
#[cfg(test)]
mod tests_site_unjudged;
#[cfg(test)]
mod tests_site_verdicts;
#[cfg(test)]
mod tests_targets;
#[cfg(test)]
mod tests_ticket;
#[cfg(test)]
mod tests_tool;
