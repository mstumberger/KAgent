//! The desk (factory flow part 4, factory.md section 5): a ready ticket of kind `project` or `self` is planned by Claude Code as a
//! `claude-plan` coder run on the owner's subscription, the plan comes back to the ticket (never as a turn of a chat model), and the
//! owner's go starts the build. `plan.rs` makes the plan, `go.rs` is the owner's go, `built.rs` sees the build end, `store.rs` keeps the state, `brief.rs` writes the brief and the hashes.
//! `auto.rs`, `queue.rs`, `pump.rs` and `doors.rs` start the plan of a ticket the owner moved to todo (section 12), `limit.rs` holds unattended work.

pub mod auto;
mod behind;
pub mod brief;
mod built;
pub mod doors;
pub mod go;
pub mod http;
pub mod limit;
mod models;
mod plan;
pub mod pump;
pub mod queue;
pub mod recommend;
pub mod settings;
pub mod store;
pub mod why;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
pub(crate) mod tests_go;
#[cfg(test)]
pub(crate) mod tests_auto;
#[cfg(test)]
mod tests_built;
#[cfg(test)]
mod tests_gate;
#[cfg(test)]
mod tests_models;
#[cfg(test)]
mod tests_hold;
#[cfg(test)]
mod tests_queue;
#[cfg(test)]
mod tests_remote;
#[cfg(test)]
mod tests_team;
#[cfg(test)]
mod tests_why;

use std::sync::{Arc, RwLock, Weak};

use kagent_core::agent::Agent;
use kagent_core::audit::remote;
use serde::Serialize;

use super::{By, Kind, Ticket, Tickets, Update};
use crate::settings::Settings;
pub use store::{Entry, Phase};

/// The coder profile of a plan run (coders.md section 3: reads and answers, changes nothing).
pub const PLAN_PROFILE: &str = "claude-plan";
/// The coder profile of a `machine` ticket's research run (factory.md section 5.12, coders.md section 14).
pub const RESEARCH_PROFILE: &str = crate::coders::research::PROFILE;

pub const RESEARCH_OFF: &str = "Machine research by Claude Code is off (coders.research): switch it on in Settings -> Coding agents -> Review and research, then click Research.";
pub const RESEARCH_STOPPED: &str = "The research run was stopped.";
pub const AUTO_OFF: &str = "Planning waits for your click (desk.autoPlan is off).";
pub const RESTARTED: &str = "KAgent was stopped while the plan was made: plan again.";
pub const PLAN_AGAIN: &str = "Plan again when you want: the Plan button.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeskError {
    /// 400.
    Invalid(String),
    /// 404.
    NotFound(String),
    /// 409.
    Conflict(String),
    /// 409 `stale`: the ticket or the plan changed after the owner read it.
    Stale(String),
    /// 403: not the owner.
    Forbidden(String),
    /// 500.
    Failed(String),
}

impl DeskError {
    pub fn message(&self) -> &str {
        match self {
            Self::Invalid(m) | Self::NotFound(m) | Self::Conflict(m) | Self::Stale(m) | Self::Forbidden(m) | Self::Failed(m) => m,
        }
    }
}

impl From<super::TicketError> for DeskError {
    fn from(e: super::TicketError) -> Self {
        match e {
            super::TicketError::NotFound(m) => Self::NotFound(m),
            other => Self::Invalid(other.message().to_string()),
        }
    }
}

/// What a start of a plan was caused by: the seam (a ticket made ready) obeys `desk.autoPlan`; a click of the owner does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Ready,
    Click,
    /// The self queue (factory.md section 10.2): not held by `desk.autoPlan`, held by the cap; its end makes no outcome of its own.
    Schedule,
    /// The owner moved the ticket to `todo` (section 12): not held by `desk.autoPlan`, held by the cap, and only with its record (`queue.rs`).
    Moved,
}

/// The bar of a self build (factory.md section 10.7), kept by the self queue: the desk asks it before and tells it after a `self` build.
pub trait SelfBar: Send + Sync {
    /// Before the build of `t` in `workflow` starts: the branch of the build, or why it does not start (said on the ticket by the bar).
    fn before(&self, t: &Ticket, workflow: &kagent_core::workflow::Definition) -> Result<String, DeskError>;
    /// The build's run started.
    fn started(&self, key: &str, run: &kagent_core::workflow::Run);
}

pub struct Desk {
    pub(super) tickets: Arc<Tickets>,
    pub(super) agent: Arc<Agent>,
    pub(crate) settings: Arc<RwLock<Settings>>,
    pub(super) files: store::Files,
    /// Every start, end and go of the desk, one at a time: two starts for one ticket are one run.
    pub(super) lock: tokio::sync::Mutex<()>,
    /// The workflow engine the owner's go starts the build in (`go.rs`).
    pub(crate) engine: std::sync::OnceLock<Arc<kagent_core::workflow::Engine>>,
    /// Where the end of a plan run is told (factory.md section 6).
    pub(super) outcomes: std::sync::OnceLock<Arc<super::outcome::Outcomes>>,
    /// The bar of a self build; without it a `self` ticket is not built (go.rs).
    pub(super) self_bar: std::sync::OnceLock<Arc<dyn SelfBar>>,
    /// The tickets that wait for a plan (section 12.4); not open: a move starts nothing.
    pub(super) queue: std::sync::OnceLock<queue::Queue>,
    /// Wakes the queue's task.
    pub(super) bell: Arc<tokio::sync::Notify>,
    /// One look at the queue at a time.
    pub(super) pumping: tokio::sync::Mutex<()>,
    me: Weak<Desk>,
    #[cfg(test)]
    pub(crate) day: std::sync::Mutex<Option<chrono::NaiveDate>>,
}

/// The desk's state of a ticket as the page reads it (factory.md section 5.4).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub key: String,
    pub kind: Option<Kind>,
    pub phase: Phase,
    pub round: u32,
    pub reason: String,
    pub plan_run: Option<String>,
    /// The parent of the plan run: what its Stop needs.
    pub plan_session: Option<String>,
    pub build_run: Option<String>,
    pub security: bool,
    pub security_paths: Vec<String>,
    pub plan: Option<String>,
    pub plan_hash: Option<String>,
    pub stale: bool,
    pub auto_plan: bool,
    pub can_plan: bool,
    pub can_go: bool,
    /// The owner said Go and it waits for a free run (section 12.7).
    pub go_waits: bool,
    /// Why Plan cannot be used now (a rule, the kind), when it cannot.
    pub plan_blocked: Option<String>,
    /// A `machine` ticket: its "plan" is the report of a research run, with no Go (factory.md section 5.12).
    pub research: bool,
    /// What Go starts when the owner does not pick, and the team's workflow (factory.md section 7.1).
    pub build: settings::Build,
    pub team_workflow: String,
    /// Who builds this ticket, as the owner chose on it (factory.md section 10.6).
    pub ticket_build: Option<settings::Build>,
    /// What the check after a self build found (section 10.8).
    pub after_build: Option<store::AfterBuild>,
    /// The models of the plan run and of the build: asked, used (null: not reported), differs.
    pub plan_model: Option<models::ModelRun>,
    pub build_model: Option<models::ModelRun>,
    /// The model Claude Code alone would build the waiting plan with, and what the plan recommended (factory.md section 5.6).
    pub build_choice: Option<recommend::BuildChoice>,
}

/// Whether the desk handles a ticket of this kind at all: `project`, `self` and (to say that it waits) `machine`.
pub fn is_work(kind: Option<Kind>) -> bool {
    matches!(kind, Some(Kind::Project | Kind::SelfWork | Kind::Machine))
}

/// The seam (factory.md section 4.7): called by the store when a ready ticket of a work kind is made. The plan starts on its own task;
/// without a desk (a test of the store, a tool test) nothing happens. A ticket made in `backlog` is "not now" (an accepted finding of
/// the session review, section 9.5): it is left alone until the owner clicks Plan.
pub fn ticket_ready(hub: &Tickets, ticket: &Ticket) {
    if !is_work(ticket.kind) || !ticket.ready || ticket.state == super::State::Backlog {
        return;
    }
    let Some(desk) = hub.desk() else {
        tracing::info!(key = %ticket.key, "ticket ready: no desk in this process, nothing starts");
        return;
    };
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
    let key = ticket.key.clone();
    // The plan belongs to the Paired device that made the ticket ready (remote.md section 10.2).
    rt.spawn(remote::scope(remote::current(), async move {
        if let Err(e) = desk.start(&key, Trigger::Ready, None).await {
            tracing::info!(key = %key, "the desk did not plan: {}", e.message());
        }
    }));
}

impl Desk {
    pub fn new(tickets: Arc<Tickets>, agent: Arc<Agent>, settings: Arc<RwLock<Settings>>, dir: std::path::PathBuf) -> Arc<Self> {
        let desk = Arc::new_cyclic(|me| Self { tickets: tickets.clone(), agent, settings, files: store::Files { dir }, lock: tokio::sync::Mutex::new(()), engine: std::sync::OnceLock::new(), outcomes: std::sync::OnceLock::new(), self_bar: std::sync::OnceLock::new(), queue: std::sync::OnceLock::new(), bell: Default::default(), pumping: tokio::sync::Mutex::new(()), me: me.clone(), #[cfg(test)] day: std::sync::Mutex::new(None) });
        tickets.attach_desk(&desk);
        desk
    }

    /// The outcomes the end of a plan run goes to (factory.md section 6.1).
    pub fn attach_outcomes(&self, outcomes: Arc<super::outcome::Outcomes>) {
        let _ = self.outcomes.set(outcomes);
    }

    /// The bar a self build goes through (factory.md section 10.7).
    pub fn attach_self_bar(&self, bar: Arc<dyn SelfBar>) {
        let _ = self.self_bar.set(bar);
    }

    /// Tell the end of a plan run: `planned` or `failed`. A round of the self queue is told by the queue, once for all (section 10.3).
    pub(super) fn ended(&self, entry: &Entry) {
        if entry.batch {
            return;
        }
        if let Some(o) = self.outcomes.get() {
            o.plan_ended(entry);
        }
    }

    pub(super) fn me(&self) -> Option<Arc<Desk>> {
        self.me.upgrade()
    }

    pub(super) fn config(&self) -> settings::DeskSection {
        self.settings.read().unwrap().desk_config()
    }

    pub(super) fn today(&self) -> chrono::NaiveDate {
        #[cfg(test)]
        if let Some(d) = *self.day.lock().unwrap() {
            return d;
        }
        store::today()
    }

    /// The desk's lock, for another part of the daemon that reads and writes a ticket's desk state (the self queue's check).
    pub(crate) async fn hold_state(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.lock.lock().await
    }

    /// The state of `key` now (a ticket the desk never saw is `waiting` with no reason).
    pub fn entry(&self, key: &str) -> Entry {
        self.files.load(key).unwrap_or_else(|| Entry::new(key))
    }

    /// Save the state, and write `note` on the ticket (`by: agent`) when there is one.
    pub(crate) fn save(&self, entry: &mut Entry, note: Option<String>) -> Result<(), DeskError> {
        entry.updated_at = chrono::Utc::now();
        self.files.save(entry).map_err(DeskError::Failed)?;
        if let Some(note) = note {
            if let Err(e) = self.tickets.update(&entry.key, Update { note: Some(note), ..Default::default() }, By::Agent) {
                tracing::warn!(key = %entry.key, "the desk's note was not written: {}", e.message());
            }
        }
        Ok(())
    }

    /// Why a plan run of this ticket cannot be started now, whoever asks (the switch and the cap are the caller's).
    pub(super) fn blocked(&self, t: &Ticket) -> Option<String> {
        match t.kind {
            Some(Kind::Project | Kind::SelfWork) => {}
            // A machine ticket is researched, not planned; the switch is the owner's (coders.md section 14.5).
            Some(Kind::Machine) => return (!self.settings.read().unwrap().coders_config().research).then(|| RESEARCH_OFF.to_string()),
            _ => return Some("the desk plans tickets of kind project, self or machine only".into()),
        }
        let project = t.project.as_deref()?;
        self.agent.rule_refuses_coder(project, PLAN_PROFILE).map(|why| format!("{why}. Allow {PLAN_PROFILE} for this project in Settings -> Projects, then plan."))
    }

    /// The hash of the ticket's brief now.
    pub(super) fn brief_hash(t: &Ticket) -> String {
        brief::sha(&brief::of_ticket(t))
    }

    fn stale(plan: Option<&str>, t: &Ticket, e: &Entry) -> bool {
        match (plan, &e.plan_hash, &e.brief_hash) {
            (Some(p), Some(h), Some(b)) => brief::plan_hash(p, b) != *h || Self::brief_hash(t) != *b,
            _ => false,
        }
    }

    /// Whether the plan that was made is not of the ticket (or the file) as it is now.
    pub(super) fn is_stale(&self, t: &Ticket, e: &Entry) -> bool {
        Self::stale(self.files.read_plan(e).as_deref(), t, e)
    }

    /// The page's view of `key`.
    pub fn view(&self, key: &str) -> Result<View, DeskError> {
        let t = self.tickets.get(key)?;
        let e = self.entry(key);
        let plan = self.files.read_plan(&e);
        let stale = Self::stale(plan.as_deref(), &t, &e);
        let blocked = self.blocked(&t);
        let security = e.security || t.labels.iter().any(|l| l == brief::SECURITY_LABEL);
        let build_choice = plan.as_deref().filter(|_| e.phase == Phase::Planned && matches!(t.kind, Some(Kind::Project | Kind::SelfWork))).map(|p| recommend::choice(&self.config(), security, p));
        let busy = matches!(e.phase, Phase::Planning | Phase::Building | Phase::Dropped);
        Ok(View {
            key: key.into(),
            kind: t.kind,
            phase: e.phase,
            round: e.round,
            reason: e.reason.clone(),
            plan_run: e.plan_run.clone(),
            plan_session: e.plan_session.clone(),
            build_run: e.build_run.clone(),
            security,
            build_choice,
            security_paths: e.security_paths.clone(),
            plan,
            plan_hash: e.plan_hash.clone(),
            stale,
            auto_plan: self.config().auto_plan,
            build: self.config().build,
            team_workflow: self.config().team_workflow,
            ticket_build: e.build,
            after_build: e.after_build.clone(),
            plan_model: self.plan_model(&e),
            build_model: self.build_model(&e),
            can_plan: blocked.is_none() && !busy && t.ready,
            can_go: e.phase == Phase::Planned && !stale && matches!(t.kind, Some(Kind::Project | Kind::SelfWork)),
            go_waits: self.queue.get().is_some_and(|q| q.go_waits(key)),
            plan_blocked: blocked,
            research: t.kind == Some(Kind::Machine),
        })
    }
}

impl Tickets {
    /// The desk a ready ticket is handed to (factory.md section 5.1).
    pub fn attach_desk(&self, desk: &Arc<Desk>) {
        let _ = self.desk.set(Arc::downgrade(desk));
    }

    pub(crate) fn desk(&self) -> Option<Arc<Desk>> {
        self.desk.get().and_then(Weak::upgrade)
    }
}
