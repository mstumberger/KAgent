//! Runs (security-checks.md section 7): one check on one target, one run per target at a time, the audit record on disk before anything
//! starts (T-13), Stop ends it at once.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use kagent_core::audit::remote;
use serde_json::json;
use tokio::task::JoinHandle;

use super::checks::{self, Check, Outcome, Report, Resolved};
use super::deep_files::TOO_MANY_FILES;
use super::deep_model::Reader;
use super::deep_run::{DEEP_AUDIT, DEEP_RETEST};
use super::findings::Finding;
use super::proof::{self, Look};
use super::server_check;
use super::server_script::{ROWS, SCRIPT_VERSION};
use super::settings::{Kind, Target};
use super::{site, site_fetch};
use super::store::{Proof, ProofState};
use super::targets::repo_folder;
use super::slot::{why_stopped, Slot};
use super::{internal, Refusal, SecCheck};

/// A site proof older than this is checked again before a run.
pub const PROOF_FRESH_SECS: i64 = 86_400;

/// Where the audit record of a run goes; a record that cannot be written stops the run.
pub trait Auditor: Send + Sync {
    fn record(&self, data: serde_json::Value) -> anyhow::Result<()>;
}

impl Auditor for kagent_core::audit::AuditLog {
    fn record(&self, data: serde_json::Value) -> anyhow::Result<()> {
        self.append_synced(kagent_core::audit::AuditKind::Seccheck, "", data).map(|_| ())
    }
}

/// What an ended run gave.
#[derive(Debug, Clone)]
pub struct Ended {
    pub outcome: Outcome,
    pub look: Option<Look>,
}

pub struct Started {
    pub run_id: String,
    pub done: JoinHandle<Ended>,
}

/// What a run works on.
struct Job {
    target: Target,
    check: &'static Check,
    resolved: Resolved,
    /// The finding a retest is about.
    retested: Option<Finding>,
    /// The model of a deep audit.
    reader: Option<Reader>,
}

/// What the owner is told when the proof could not be read again. The proof rule holds also for a bad certificate (section 17.8).
fn second_look(why: &str) -> String {
    match why.strip_prefix(proof::BAD_CERTIFICATE) {
        Some(reason) => format!("The proof could not be read again because the certificate is not accepted: {reason}. Fix the certificate or renew the proof."),
        None => why.to_string(),
    }
}

/// A run whose start is in the audit log and whose check has not begun. It never stays open: dropped before that (the caller gave up, or
/// its phone is out), it ends as stopped, in the log and in the list. A daemon that stops meanwhile is covered by `close_open_runs`.
struct Begun {
    sec: Arc<SecCheck>,
    run_id: String,
    target: String,
    /// Whether it is in the list already: a server that is proved again first is.
    listed: bool,
    over: bool,
}

impl Begun {
    fn end(&mut self, code: &str, state: &str, outcome: Outcome) {
        self.over = true;
        if self.sec.audit(json!({"phase": "end", "run": self.run_id, "target": self.target, "refused": code})).is_err() {
            tracing::warn!("security check: the audit record of the end of run {} could not be written", self.run_id);
        }
        if self.listed {
            if let Err(e) = self.sec.store.run_ended(&self.run_id, state, &outcome, None, self.sec.now()) {
                tracing::warn!("security check: the end of a run could not be stored: {e}");
            }
        }
    }

    fn refused(mut self, refusal: &Refusal) {
        match refusal.code {
            "stopped" => self.end("stopped", "stopped", Outcome::Skipped(why_stopped())),
            code => self.end(code, "refused", Outcome::Failed(refusal.message.clone())),
        }
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        if !self.over {
            self.end("stopped", "stopped", Outcome::Skipped(why_stopped()));
        }
    }
}

impl SecCheck {
    pub(super) fn audit(&self, data: serde_json::Value) -> Result<(), Refusal> {
        self.deps.audit.record(data).map_err(|_| Refusal::new("audit_failed", "the audit record could not be written, so nothing was started"))
    }

    /// A success of this very target; no row of its id, kind and value proves nothing.
    fn proven(&self, target: &Target, how: &str) -> Result<(), Refusal> {
        match self.store.proof_result(target, Ok((how, self.now()))).map_err(internal)? {
            0 => Err(Refusal::new("not_proven", "no proof is kept for this target: remove it and add it again")),
            _ => Ok(()),
        }
    }

    /// Nothing starts on a section that was changed outside KAgent (section 4).
    pub(super) fn confirmed(&self) -> Result<(), Refusal> {
        if self.changed_outside() {
            return Err(Refusal::new("changed_outside", "the settings file was changed outside KAgent: confirm the list first"));
        }
        Ok(())
    }

    /// The target of the list that a check of the table may run on (T-01, T-16).
    fn admitted(&self, target: &str, check: &str) -> Result<(Target, &'static Check), Refusal> {
        let target = self.target(target)?;
        let check = checks::check(check).ok_or_else(|| Refusal::new("unknown_check", "there is no such check"))?;
        if !check.kinds.contains(&target.kind) {
            return Err(Refusal::new("wrong_kind", format!("the check {} does not run on a {}", check.id, target.kind.word())));
        }
        Ok((target, check))
    }

    /// Proven, and looked at again (T-02): a repository folder before every run, a site proof older than a day. The check `proof`
    /// is the one that runs without it.
    pub async fn ready(&self, target: &Target, check: &Check) -> Result<Resolved, Refusal> {
        let proof = self.store.proof(target).map_err(internal)?;
        if check.id != checks::PROOF {
            match proof.state(self.now()) {
                ProofState::Unproven => return Err(Refusal::new("not_proven", "the ownership of this target is not proven")),
                ProofState::Lapsed => return Err(Refusal::new("lapsed", "the proof of this target has lapsed: verify it again")),
                ProofState::Proven => {}
            }
        }
        match target.kind {
            Kind::Repo => {
                let now = repo_folder(&target.value, &self.deps.home).ok().filter(|p| p.to_str() == Some(target.value.as_str()));
                now.map(Resolved::Repo).ok_or_else(|| Refusal::new("not_proven", "the folder is no longer the one that was registered"))
            }
            Kind::Site => {
                if check.id != checks::PROOF && proof.last_success.is_none_or(|at| self.now() - at > PROOF_FRESH_SECS) {
                    let look = proof::look(self.deps.resolver.clone(), self.deps.fetcher.as_ref(), &target.value, &proof.token).await;
                    match &look.problem {
                        None => self.proven(target, "file")?,
                        Some(why) => {
                            self.store.proof_result(target, Err(why)).map_err(internal)?;
                            return Err(Refusal::new("not_proven", second_look(why)));
                        }
                    }
                }
                Ok(Resolved::Site { host: target.value.clone(), token: proof.token })
            }
            Kind::Server => {
                if check.id != checks::PROOF {
                    self.server_reproved(target, &proof).await?;
                }
                Ok(Resolved::Server { alias: target.value.clone(), token: proof.token })
            }
        }
    }

    /// Whether this run begins with a read of the server's proof.
    fn proves_first(&self, target: &Target, check: &Check) -> Result<bool, Refusal> {
        let proof = self.store.proof(target).map_err(internal)?;
        Ok(target.kind == Kind::Server && check.id != checks::PROOF && proof.state(self.now()) == ProofState::Proven && self.server_proof_due(proof.last_success))
    }

    /// A server proof older than a day is read again. Without ssh nothing can be read, and the check says so itself.
    fn server_proof_due(&self, proven_at: Option<i64>) -> bool {
        proven_at.is_none_or(|at| self.now() - at > PROOF_FRESH_SECS) && self.deps.ssh.program().is_some()
    }

    /// Before anything else goes to a server: a proof older than a day is read again (runs, and the passes of the attack signs).
    pub(super) async fn server_reproved(&self, target: &Target, proof: &Proof) -> Result<(), Refusal> {
        if !self.server_proof_due(proof.last_success) {
            return Ok(());
        }
        match server_check::prove(&self.deps.ssh, &target.value, &proof.token).await {
            Ok(()) => self.proven(target, "file"),
            Err(gone) => {
                self.store.proof_result(target, Err(gone.why())).map_err(internal)?;
                Err(Refusal::new("not_proven", gone.why()))
            }
        }
    }

    /// Starts one check on one target. `who` is for the audit record. Refused while the switch is off.
    pub async fn start(self: &Arc<Self>, target: &str, check: &str, who: &str) -> Result<Started, Refusal> {
        self.start_for(target, check, who, None).await
    }

    /// `start`; `retested` is the finding a retest is about (section 20.3), whose record the run writes when it ends.
    pub(super) async fn start_for(self: &Arc<Self>, target: &str, check: &str, who: &str, retested: Option<Finding>) -> Result<Started, Refusal> {
        if !self.config().enabled {
            return Err(Refusal::new("off", "security checks are switched off"));
        }
        let (target, check) = self.admitted(target, check)?;
        self.launch(target, check, who, retested).await
    }

    pub(super) async fn launch(self: &Arc<Self>, target: Target, check: &'static Check, who: &str, retested: Option<Finding>) -> Result<Started, Refusal> {
        self.confirmed()?;
        // Before anything else: without a model that may read this code there is no run (section 21.2).
        let reader = if check.id == DEEP_AUDIT.id { Some(self.deep_reader(&target)?) } else { None };
        let run_id = format!("r_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let slot = self.claim(&target.id, &run_id)?;
        let mut record = json!({"phase": "start", "run": run_id, "target": target.id, "check": check.id, "version": check.version, "at": self.now(), "who": who});
        // What goes over the owner's ssh is named by the script's version and its rows; the proof has its own constant one.
        if target.kind == Kind::Server && check.id != checks::PROOF {
            record["script"] = json!(SCRIPT_VERSION);
            record["rows"] = json!(ROWS.iter().map(|r| r.0).collect::<Vec<_>>());
        }
        if let Some(reader) = &reader {
            record["model"] = json!(reader.model_ref);
            record["cloud"] = json!(!reader.local);
        }
        if let Some(finding) = &retested {
            record["retest"] = json!(finding.id);
        }
        self.audit(record)?;
        // A server that has to be proved again is listed before that, so the page has the run and its Stop during the read.
        let mut begun = Begun { sec: self.clone(), run_id: run_id.clone(), target: target.id.clone(), listed: false, over: false };
        if self.proves_first(&target, check)? {
            self.store.run_opened(&run_id, &target.id, check.id, check.version, self.now()).map_err(internal)?;
            begun.listed = true;
        }
        // Stop also ends the proof that is read again before a run: the read is dropped, ssh is killed and nothing more is sent.
        let ready = tokio::select! {
            biased;
            _ = slot.stopped() => Err(Refusal::new("stopped", "the run was stopped before it started")),
            ready = self.ready(&target, check) => ready,
        };
        let resolved = match ready {
            Ok(r) => r,
            Err(refusal) => {
                begun.refused(&refusal);
                return Err(refusal);
            }
        };
        if !begun.listed {
            self.store.run_opened(&run_id, &target.id, check.id, check.version, self.now()).map_err(internal)?;
        }
        // `work` ends it from here on.
        begun.over = true;
        let (sec, id) = (self.clone(), run_id.clone());
        // The phone behind it goes along: the record of the end names it too.
        let done = tokio::spawn(remote::scope(remote::current(), async move { sec.work(slot, id, Job { target, check, resolved, retested, reader }).await }));
        Ok(Started { run_id, done })
    }

    async fn work(self: Arc<Self>, slot: Slot, run_id: String, job: Job) -> Ended {
        let Job { target, check, resolved, retested, reader } = job;
        let tools = checks::Tools { resolver: self.deps.resolver.clone(), fetcher: self.deps.fetcher.clone(), code: self.code_env(), ssh: self.deps.ssh.clone(), now: self.now() };
        let limit = if reader.is_some() { self.deep_limit() } else { Duration::from_millis(self.limit_ms.load(Ordering::SeqCst)) };
        let env = site_fetch::Env { resolver: self.deps.resolver.clone(), net: self.deps.site.clone(), now: self.now() };
        let one = async {
            match &resolved {
                Resolved::Repo(dir) if check.id == DEEP_RETEST.id => self.deep_look(dir, retested.as_ref()).await,
                Resolved::Repo(dir) if reader.is_some() => self.deep_audit(dir, &target, reader.as_ref(), &run_id, slot.token()).await,
                Resolved::Site { host, .. } if check.id != checks::PROOF => site::run(check.id, host, &env).await,
                _ => checks::run(check, &resolved, &tools).await,
            }
        };
        let (mut report, stopped) = tokio::select! {
            biased;
            _ = slot.stopped() => (Report::ended(Outcome::Skipped(why_stopped())), true),
            // Dropping the check kills its child process.
            report = tokio::time::timeout(limit, one) => (report.unwrap_or_else(|_| Report::ended(Outcome::Failed("took too long".into()))), false),
        };
        let now = self.now();
        if let Some(look) = &report.look {
            let result = look.problem.as_deref().map_or(Ok(("file", now)), Err);
            let kept = self.store.proof_result(&target, result).unwrap_or_else(|e| {
                tracing::warn!("security check: the proof could not be stored: {e}");
                0
            });
            if kept == 0 && report.outcome == Outcome::Ran {
                report.outcome = Outcome::Failed("the proof could not be kept".into());
            }
        }
        let partial = report.partial();
        let (look, note) = (report.look.take(), report.note.take());
        let (sec, id, run) = (self.clone(), target.id.clone(), run_id.clone());
        // The record of a retest is written before the run shows as ended, so whoever sees it ended sees the record.
        let stored = tokio::task::spawn_blocking(move || {
            // What a retest saw belongs to the check that made the finding.
            let under = retested.as_ref().map_or(check.id, |f| f.check.as_str());
            let outcome = sec.store.apply(&id, under, &report, now).ok();
            if let Some(finding) = retested {
                sec.retest_ended(&finding, check.version, &run, &report, outcome.as_ref(), now);
            }
            outcome
        })
        .await;
        let outcome = stored.ok().flatten().unwrap_or_else(|| Outcome::Failed("the results could not be stored".into()));
        let state = match outcome.why() {
            _ if stopped => "stopped",
            // Refused before anything was asked (section 21.4).
            Some(TOO_MANY_FILES) => "refused",
            _ => "done",
        };
        if let Err(e) = if partial { self.store.run_partial(&run_id) } else { Ok(()) }.and_then(|()| self.store.run_ended(&run_id, state, &outcome, note.as_deref(), now)) {
            tracing::warn!("security check: the end of a run could not be stored: {e}");
        }
        let findings = self.store.findings(Some(&target.id), Some("open"), now).map(|f| f.len()).unwrap_or(0);
        if self.audit(json!({"phase": "end", "run": run_id, "target": target.id, "check": check.id, "outcome": outcome.word(), "openFindings": findings})).is_err() {
            tracing::warn!("security check: the audit record of the end of run {run_id} could not be written");
        }
        self.sweep();
        drop(slot);
        Ended { outcome, look }
    }

    pub fn sweep(&self) {
        let now = self.now();
        if let Err(e) = self.store.sweep_evidence(now).and_then(|_| self.store.prune_runs(now)) {
            tracing::warn!("security check: the sweep failed: {e}");
        }
    }

    /// The owner's Verify: the check `proof` for a site or a server (also with the switch off), the folder again for a repository.
    pub async fn verify(self: &Arc<Self>, target: &str, who: &str) -> Result<Target, Refusal> {
        let target = self.target(target)?;
        self.confirmed()?;
        match target.kind {
            Kind::Repo => {
                let _slot = self.claim(&target.id, "verify")?;
                self.audit(json!({"phase": "verify", "target": target.id, "check": checks::PROOF, "at": self.now(), "who": who}))?;
                let ok = repo_folder(&target.value, &self.deps.home).is_ok_and(|p| p.to_str() == Some(target.value.as_str()));
                if !ok {
                    let why = "the folder is no longer the one that was registered";
                    self.store.proof_result(&target, Err(why)).map_err(internal)?;
                    return Err(Refusal::new("not_proven", why));
                }
                self.proven(&target, "registered")?;
                Ok(target)
            }
            Kind::Site | Kind::Server => {
                let (target, check) = self.admitted(&target.id, checks::PROOF)?;
                let started = self.launch(target.clone(), check, who, None).await?;
                let ended = started.done.await.map_err(internal)?;
                if ended.outcome == Outcome::Ran {
                    return Ok(target);
                }
                let code = if ended.look.is_some_and(|l| l.address_refused) { "address_refused" } else { "not_proven" };
                Err(Refusal::new(code, ended.outcome.why().unwrap_or("the proof was not found").to_string()))
            }
        }
    }
}
