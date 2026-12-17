//! The plan run (factory.md sections 5.1, 5.3 and 5.5): the checks before it, the start under a session nobody is at (its report is
//! stored, never a turn), the end back on the ticket, and the state a restart leaves.

use std::sync::Arc;

use kagent_core::agent::children::{ChildStatus, CoderRequest, End};
use kagent_core::session::SessionOrigin;

use super::{brief, store::Phase, Desk, DeskError, Entry, Trigger, AUTO_OFF, PLAN_AGAIN, PLAN_PROFILE, RESTARTED};
use crate::tickets::{By, Link, LinkKind, State, Update};

fn cut(text: &str, n: usize) -> String {
    kagent_core::agent::children::cut(text, n).to_string()
}

impl Desk {
    /// Start a plan run of `key` (`changes`: the owner's words for a new round). One at a time per ticket; the reasons it does not
    /// start are written on the ticket and answered as errors.
    pub async fn start(&self, key: &str, trigger: Trigger, changes: Option<String>) -> Result<Entry, DeskError> {
        let _guard = self.lock.lock().await;
        let t = self.tickets.get(key)?;
        let mut e = self.entry(key);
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
        let today = self.today();
        let used = self.files.count(today);
        if used >= cfg.plans_per_day {
            return Err(self.wait(&mut e, format!("{used} plan runs today, the most desk.plansPerDay allows: plan it tomorrow, or raise the cap."))?);
        }
        let previous = changes.as_ref().and_then(|_| self.files.read_plan(&e));
        let changes_pair = match (&changes, &previous) {
            (Some(words), Some(plan)) => Some((plan.as_str(), words.as_str())),
            (Some(words), None) => Some(("(no earlier plan was kept)", words.as_str())),
            _ => None,
        };
        let prompt = brief::plan_prompt(&t, changes_pair);
        let brief_hash = Self::brief_hash(&t);
        let round = e.round + 1;
        let (session, run) = match self.launch(&t, round, prompt).await {
            Ok(ids) => ids,
            Err(why) => {
                e.phase = Phase::Failed;
                e.reason = format!("The plan run could not start: {why}.");
                let note = format!("{} {PLAN_AGAIN}", e.reason);
                self.save(&mut e, Some(note))?;
                return Err(DeskError::Conflict(e.reason.clone()));
            }
        };
        if let Err(err) = self.files.add_count(today) {
            tracing::warn!(key, "the day's count of plan runs was not written: {err}");
        }
        e.phase = Phase::Planning;
        e.round = round;
        e.plan_run = Some(run.clone());
        e.plan_session = Some(session.clone());
        e.brief_hash = Some(brief_hash);
        e.batch = trigger == Trigger::Schedule;
        e.reason.clear();
        self.save(&mut e, None)?;
        let mut links = t.links.clone();
        links.push(Link { kind: LinkKind::Conversation, value: run.clone(), label: format!("plan run {round}") });
        let note = format!("Planning (round {round}): Claude Code reads the project and writes the plan.");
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

    /// Wait, with `why` on the ticket (once: the same reason twice is not noted again). The error for a click.
    fn wait(&self, e: &mut Entry, why: String) -> Result<DeskError, DeskError> {
        let changed = e.reason != why || e.phase != Phase::Waiting;
        if e.phase != Phase::Failed && e.phase != Phase::Planned {
            e.phase = Phase::Waiting;
        }
        e.reason = why.clone();
        self.save(e, changed.then(|| why.clone()))?;
        Ok(DeskError::Conflict(why))
    }

    /// The session nobody is at, and the coder run under it.
    async fn launch(&self, t: &crate::tickets::Ticket, round: u32, prompt: String) -> Result<(String, String), String> {
        let project = t.project.clone().ok_or("the ticket has no project")?;
        let profile = self.agent.coder_profile(PLAN_PROFILE).ok_or_else(|| format!("there is no coder profile {PLAN_PROFILE}"))?;
        let launcher = self.agent.coder_launcher().ok_or("coding agents are not available in this process")?;
        let folder = launcher.resolve_project(&project, None)?;
        let store = self.agent.store();
        let mut meta = store.create_with(&format!("Desk: {} plan {round}", t.key), SessionOrigin::Run, None).await.map_err(|e| e.to_string())?;
        meta.project = Some(folder.to_string_lossy().to_string());
        store.save_meta(&meta).await.map_err(|e| e.to_string())?;
        let description = cut(&format!("Plan {}: {}", t.key, t.title), kagent_core::agent::children::MAX_DESCRIPTION_CHARS);
        let req = CoderRequest { parent: meta.id.clone(), description, prompt, profile, project: folder, model: None };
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
        let plan = end.output.trim().to_string();
        let failed = match end.status {
            ChildStatus::Done if plan.is_empty() => Some("The plan run ended without a plan.".to_string()),
            ChildStatus::Done => None,
            ChildStatus::Cancelled => Some("The plan run was stopped.".into()),
            _ => {
                let error = end.error.unwrap_or_else(|| "no reason given".into());
                Some(if error.starts_with("usage limit reached") { format!("The plan run stopped: Claude Code's usage limit is reached ({error}).") } else { format!("The plan run failed: {error}.") })
            }
        };
        if let Some(reason) = failed {
            e.phase = Phase::Failed;
            e.reason = reason.clone();
            if self.save(&mut e, Some(format!("{reason} {PLAN_AGAIN}"))).is_ok() {
                self.ended(&e);
            }
            return;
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
            if self.save(&mut e, Some(format!("{RESTARTED} {PLAN_AGAIN}"))).is_ok() {
                self.ended(&e);
            }
            n += 1;
        }
        n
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
    desk.finish(&key, &run, end).await;
}
