//! The plan run (factory.md sections 5.1, 5.3 and 5.5): the checks before it, the start under a session nobody is at (its report is
//! stored, never a turn), the end back on the ticket, and the state a restart leaves.

use std::sync::Arc;

use kagent_core::agent::children::{ChildStatus, CoderRequest, End};
use kagent_core::session::SessionOrigin;

use super::auto::{Check, CHANGED};
use super::queue::Item;
use super::{brief, store::Phase, Desk, DeskError, Entry, Trigger, AUTO_OFF, PLAN_AGAIN, PLAN_PROFILE, RESEARCH_PROFILE, RESEARCH_STOPPED, RESTARTED};
use crate::tickets::{By, Kind, Link, LinkKind, State, Update};

/// What a `machine` ticket's failed research says, as `PLAN_AGAIN` for a plan.
pub const RESEARCH_AGAIN: &str = "Research again when you want: the Research button.";

fn cut(text: &str, n: usize) -> String {
    kagent_core::agent::children::cut(text, n).to_string()
}

impl Desk {
    /// Start a plan run of `key` (`changes`: the owner's words for a new round). One at a time per ticket; the reasons it does not
    /// start are written on the ticket and answered as errors.
    pub async fn start(&self, key: &str, trigger: Trigger, changes: Option<String>) -> Result<Entry, DeskError> {
        self.start_bound(key, trigger, changes, None).await
    }

    /// As `start`, for a record of the queue (section 12.5): the record is checked against the very ticket the brief is made from, so
    /// nothing that changed since the move is planned.
    pub(super) async fn start_bound(&self, key: &str, trigger: Trigger, changes: Option<String>, record: Option<&Item>) -> Result<Entry, DeskError> {
        let _guard = self.lock.lock().await;
        let t = self.tickets.get(key)?;
        let mut e = self.entry(key);
        if let Some(item) = record {
            match self.check_item(item, Some(&t), &e) {
                Check::Ok => {}
                Check::Changed => return Err(DeskError::Stale(CHANGED.into())),
                _ => return Err(DeskError::Conflict(format!("the move of {key} does not hold any more"))),
            }
            // Moved back from `dropped`: the desk opens the ticket again.
            if e.phase == Phase::Dropped {
                e.phase = Phase::Waiting;
            }
        }
        match e.phase {
            Phase::Planning => return Err(DeskError::Conflict(format!("a plan of {key} is being made"))),
            Phase::Building => return Err(DeskError::Conflict(format!("{key} is being built: run {}", e.build_run.clone().unwrap_or_default()))),
            Phase::Dropped => return Err(DeskError::Conflict(format!("{key} was dropped at the desk"))),
            _ => {}
        }
        if trigger == Trigger::Ready && e.round > 0 {
            // The seam once more for a ticket the desk planned already (a second call): nothing new.
            return Ok(e);
        }
        if !t.ready {
            return Err(DeskError::Invalid(format!("{key} is not ready: {}", t.missing().iter().map(|m| m.question()).collect::<Vec<_>>().join(" "))));
        }
        if let Some(why) = self.blocked(&t) {
            return Err(self.wait(&mut e, why)?);
        }
        let cfg = self.config();
        if trigger == Trigger::Ready && !cfg.auto_plan {
            return Err(self.wait(&mut e, AUTO_OFF.into())?);
        }
        let machine = t.kind == Some(Kind::Machine);
        let today = self.today();
        if machine {
            // A machine ticket is researched (factory.md section 5.12): its own cap, the tool; a research has no rounds of changes.
            if changes.is_some() {
                return Err(DeskError::Invalid("a research has no rounds of changes: click Research for a new one".into()));
            }
            if let Err(why) = self.research_ready() {
                return Err(self.wait(&mut e, why)?);
            }
        } else if let Some(why) = self.cap_reached() {
            return Err(self.wait(&mut e, why)?);
        }
        let previous = changes.as_ref().and_then(|_| self.files.read_plan(&e));
        let changes_pair = match (&changes, &previous) {
            (Some(words), Some(plan)) => Some((plan.as_str(), words.as_str())),
            (Some(words), None) => Some(("(no earlier plan was kept)", words.as_str())),
            _ => None,
        };
        let prompt = if machine { brief::research_prompt(&t) } else { brief::plan_prompt(&t, changes_pair) };
        let brief_hash = Self::brief_hash(&t);
        let round = e.round + 1;
        let (what, again) = words(machine);
        let (session, run) = match self.launch(&t, round, prompt).await {
            Ok(ids) => ids,
            Err(why) => {
                e.phase = Phase::Failed;
                e.reason = format!("The {what} run could not start: {why}.");
                let note = format!("{} {again}", e.reason);
                self.save(&mut e, Some(note))?;
                return Err(DeskError::Conflict(e.reason.clone()));
            }
        };
        // A research run is counted by the coders' own cap (coders.researchPerDay), when it is admitted.
        if !machine {
            if let Err(err) = self.files.add_count(today) {
                tracing::warn!(key, "the day's count of plan runs was not written: {err}");
            }
        }
        e.phase = Phase::Planning;
        e.round = round;
        e.plan_run = Some(run.clone());
        e.plan_session = Some(session.clone());
        e.brief_hash = Some(brief_hash);
        e.batch = trigger == Trigger::Schedule;
        e.reason.clear();
        self.save(&mut e, None)?;
        // A Go that waited was for the plan before this one.
        self.forget_go(key);
        let mut links = t.links.clone();
        links.push(Link { kind: LinkKind::Conversation, value: run.clone(), label: format!("{what} run {round}") });
        let note = if machine {
            format!("Researching (round {round}): Claude Code reads this computer through KAgent's read-only tools; what it reads goes to Anthropic.")
        } else {
            format!("Planning (round {round}): Claude Code reads the project and writes the plan.")
        };
        if let Err(err) = self.tickets.update(key, Update { note: Some(note), links: Some(links), ..Default::default() }, By::Agent) {
            tracing::warn!(key, "the desk's note was not written: {}", err.message());
        }
        if let Some(me) = self.me() {
            tokio::spawn(watch(me, key.to_string(), session, run));
        }
        Ok(e)
    }

    /// The self queue holds a ticket back (its cap, the reserve: factory.md section 10.2): `why` on the ticket, once, and no run.
    /// A ticket that is planning, planned, building or dropped is left as it is.
    pub async fn hold(&self, key: &str, why: String) -> Result<(), DeskError> {
        let _guard = self.lock.lock().await;
        let mut e = self.entry(key);
        if matches!(e.phase, Phase::Planning | Phase::Planned | Phase::Building | Phase::Dropped) {
            return Ok(());
        }
        self.wait(&mut e, why).map(|_| ())
    }

    /// The day's cap of plan runs, in words, when it is reached.
    pub(super) fn cap_reached(&self) -> Option<String> {
        let used = self.files.count(self.today());
        (used >= self.config().plans_per_day).then(|| format!("{used} plan runs today, the most desk.plansPerDay allows: plan it tomorrow, or raise the cap."))
    }

    /// Wait, with `why` on the ticket (once: the same reason twice is not noted again). The error for a click.
    pub(super) fn wait(&self, e: &mut Entry, why: String) -> Result<DeskError, DeskError> {
        let changed = e.reason != why || e.phase != Phase::Waiting;
        if !matches!(e.phase, Phase::Failed | Phase::Planned | Phase::Built) {
            e.phase = Phase::Waiting;
        }
        e.reason = why.clone();
        self.save(e, changed.then(|| why.clone()))?;
        Ok(DeskError::Conflict(why))
    }

    /// Why a research run cannot start now (the tool, the switch, the day's cap: the launcher's words), with the first letter up.
    pub(super) fn research_ready(&self) -> Result<(), String> {
        let profile = self.agent.coder_profile(RESEARCH_PROFILE).ok_or_else(|| format!("there is no coder profile {RESEARCH_PROFILE}"))?;
        let launcher = self.agent.coder_launcher().ok_or("coding agents are not available in this process")?;
        launcher.available(&profile).map_err(|why| {
            let mut c = why.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() + "."
        })
    }

    /// The session nobody is at, and the coder run under it: a plan run in the ticket's project, or a `machine` ticket's research run.
    async fn launch(&self, t: &crate::tickets::Ticket, round: u32, prompt: String) -> Result<(String, String), String> {
        let machine = t.kind == Some(Kind::Machine);
        let name = if machine { RESEARCH_PROFILE } else { PLAN_PROFILE };
        let profile = self.agent.coder_profile(name).ok_or_else(|| format!("there is no coder profile {name}"))?;
        let launcher = self.agent.coder_launcher().ok_or("coding agents are not available in this process")?;
        let folder = if machine { None } else { Some(launcher.resolve_project(&t.project.clone().ok_or("the ticket has no project")?, None)?) };
        let store = self.agent.store();
        let (what, _) = words(machine);
        let mut meta = store.create_with(&format!("Desk: {} {what} {round}", t.key), SessionOrigin::Run, None).await.map_err(|e| e.to_string())?;
        meta.project = folder.as_ref().map(|f| f.to_string_lossy().to_string());
        store.save_meta(&meta).await.map_err(|e| e.to_string())?;
        let folder = folder.unwrap_or_default();
        let description = cut(&format!("{} {}: {}", if machine { "Research" } else { "Plan" }, t.key, t.title), kagent_core::agent::children::MAX_DESCRIPTION_CHARS);
        // `desk.planModel` for a plan run; a research run names none (factory.md section 5.3).
        let model = (!machine).then(|| self.config().plan_model).filter(|m| !m.is_empty());
        let req = CoderRequest { parent: meta.id.clone(), description, prompt, profile, project: folder, model, resume: None, isolation: Default::default(), no_digest: false };
        match self.agent.start_coder(req).await {
            Ok(view) => Ok((meta.id, view.id)),
            Err(e) => {
                let _ = self.agent.delete_session(&meta.id).await;
                Err(e.to_string())
            }
        }
    }

    /// The run ended: the plan, or the reason, back on the ticket. A run the desk no longer waits for changes nothing.
    pub(super) async fn finish(&self, key: &str, run: &str, end: End) {
        let _guard = self.lock.lock().await;
        let mut e = self.entry(key);
        if e.phase != Phase::Planning || e.plan_run.as_deref() != Some(run) {
            return;
        }
        let machine = self.tickets.get(key).is_ok_and(|t| t.kind == Some(Kind::Machine));
        let (what, again) = words(machine);
        let plan = end.output.trim().to_string();
        let failed = match end.status {
            ChildStatus::Done if plan.is_empty() => Some(if machine { "The research run ended without a report.".to_string() } else { "The plan run ended without a plan.".to_string() }),
            ChildStatus::Done => None,
            ChildStatus::Cancelled => Some(if machine { RESEARCH_STOPPED.to_string() } else { "The plan run was stopped.".into() }),
            _ => {
                let error = end.error.unwrap_or_else(|| "no reason given".into());
                Some(if error.starts_with("usage limit reached") { format!("The {what} run stopped: Claude Code's usage limit is reached ({error}).") } else { format!("The {what} run failed: {error}.") })
            }
        };
        if let Some(reason) = failed {
            e.phase = Phase::Failed;
            e.reason = reason.clone();
            if self.save(&mut e, Some(format!("{reason} {again}"))).is_ok() {
                self.ended(&e);
            }
            return;
        }
        if machine {
            return self.research_back(key, e, &plan);
        }
        let path = match self.files.save_plan(key, e.round, &plan) {
            Ok(p) => p,
            Err(err) => {
                e.phase = Phase::Failed;
                e.reason = format!("The plan could not be kept: {err}.");
                let note = e.reason.clone();
                let _ = self.save(&mut e, Some(note));
                return;
            }
        };
        let paths = brief::safety_paths(&plan);
        e.phase = Phase::Planned;
        e.plan_file = Some(path.to_string_lossy().to_string());
        e.plan_hash = Some(brief::plan_hash(&plan, e.brief_hash.as_deref().unwrap_or_default()));
        e.security = !paths.is_empty();
        e.security_paths = paths.clone();
        e.reason.clear();
        if let Err(err) = self.save(&mut e, None) {
            tracing::warn!(key, "the desk's state was not saved: {}", err.message());
            return;
        }
        let Ok(t) = self.tickets.get(key) else { return };
        let mut note = String::new();
        if !paths.is_empty() {
            note.push_str(&format!("This plan touches the safety of the system ({}): it needs your click in the window. ", paths.join(", ")));
        }
        note.push_str(&format!("Plan {} by Claude Code is ready: read it, then Go, Ask for changes or Drop.\n{}", e.round, cut(&plan, 300)));
        let mut update = Update { note: Some(cut(&note, crate::tickets::MAX_NOTE)), ..Default::default() };
        if matches!(t.state, State::Todo | State::Backlog | State::InProgress) {
            update.state = Some(State::InReview);
        }
        if !paths.is_empty() && !t.labels.iter().any(|l| l == brief::SECURITY_LABEL) {
            let mut labels = t.labels.clone();
            labels.push(brief::SECURITY_LABEL.into());
            update.labels = Some(labels);
        }
        if let Err(err) = self.tickets.update(key, update, By::Agent) {
            tracing::warn!(key, "the plan's note was not written: {}", err.message());
        }
        // After the plan's note and the security label: the outcome reads the ticket as it is now.
        self.ended(&e);
    }

    /// A `machine` ticket's research came back (factory.md section 5.12): the report on the ticket, phase `planned` with no Go, the outcome.
    fn research_back(&self, key: &str, mut e: Entry, report: &str) {
        let path = match self.files.save_round(key, "research", e.round, report) {
            Ok(p) => p,
            Err(err) => {
                e.phase = Phase::Failed;
                e.reason = format!("The research report could not be kept: {err}.");
                let note = e.reason.clone();
                let _ = self.save(&mut e, Some(note));
                return;
            }
        };
        e.phase = Phase::Planned;
        e.plan_file = Some(path.to_string_lossy().to_string());
        e.plan_hash = Some(brief::plan_hash(report, e.brief_hash.as_deref().unwrap_or_default()));
        e.reason.clear();
        if let Err(err) = self.save(&mut e, None) {
            tracing::warn!(key, "the desk's state was not saved: {}", err.message());
            return;
        }
        let Ok(t) = self.tickets.get(key) else { return };
        let note = format!("Research {} by Claude Code is ready: read it on the ticket. A change it recommends is made in chat with KAgent's own tools, each with your card.\n{}", e.round, cut(report, 300));
        let mut update = Update { note: Some(cut(&note, crate::tickets::MAX_NOTE)), ..Default::default() };
        if matches!(t.state, State::Todo | State::Backlog | State::InProgress) {
            update.state = Some(State::InReview);
        }
        if let Err(err) = self.tickets.update(key, update, By::Agent) {
            tracing::warn!(key, "the research's note was not written: {}", err.message());
        }
        self.ended(&e);
    }

    /// Daemon start (factory.md section 5.5): a plan run that a daemon before this one left cannot bring its plan any more.
    pub async fn recover(&self) -> usize {
        let _guard = self.lock.lock().await;
        let mut n = 0;
        for mut e in self.files.all() {
            if e.phase != Phase::Planning {
                continue;
            }
            let known = match (&e.plan_session, &e.plan_run) {
                (Some(s), Some(r)) => self.agent.child_of(s, r).is_some(),
                _ => false,
            };
            if known {
                continue;
            }
            e.phase = Phase::Failed;
            e.reason = RESTARTED.into();
            let machine = self.tickets.get(&e.key).is_ok_and(|t| t.kind == Some(Kind::Machine));
            if self.save(&mut e, Some(format!("{RESTARTED} {}", words(machine).1))).is_ok() {
                self.ended(&e);
            }
            n += 1;
        }
        n
    }
}

/// The word of a run and what its failure says to do: a plan run, or a `machine` ticket's research run.
fn words(machine: bool) -> (&'static str, &'static str) {
    if machine {
        ("research", RESEARCH_AGAIN)
    } else {
        ("plan", PLAN_AGAIN)
    }
}

/// Wait for the end of the run, then hand it to the desk.
async fn watch(desk: Arc<Desk>, key: String, session: String, run: String) {
    let Some((_, _, mut rx)) = desk.agent.child_of(&session, &run) else { return };
    let end = loop {
        if let Some(end) = rx.borrow().clone() {
            break end;
        }
        if rx.changed().await.is_err() {
            return;
        }
    };
    desk.keep_model(&key, &run).await;
    desk.finish(&key, &run, end).await;
    desk.wake();
}
