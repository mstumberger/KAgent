//! What starts a flow, answers one of its nodes and stops it where it would ask with nobody there (flows.md sections 2.5 to 2.7, security work).

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};

use super::definition::{FlowDefinition, Known, Node, StartBy};
use super::output::Output;
use super::state::{Ask, AskKind, NodeState, CONTINUE};
use crate::agent::children::authority::Authority;
use crate::workflow::definition::Kind;
use crate::workflow::engine::{Engine, EngineError, Extra, StartRequest, TriggerStart};
use crate::workflow::event::Event;
use crate::workflow::model::{QuestionState, Run, RunState, TaskState};

/// The flow a name stands for.
pub type FlowLookup = Arc<dyn Fn(&str) -> Result<FlowDefinition, String> + Send + Sync>;

/// Starts of one flow in an hour: by the owner's hand, and with nobody there.
pub const MAX_STARTS_BY_HAND: usize = 20;
pub const MAX_STARTS_UNATTENDED: usize = 3;

/// What starts a flow (flows.md section 3.1). Whether the owner is there follows from it and is said nowhere else.
pub enum FlowBy {
    /// The route of flows.md section 2.9: the owner's hand.
    Hand,
    /// The tool `flow_run` (flows.md section 3.4), after the owner's yes. `attended`: the yes was their own click. `limit`: what the conversation
    /// holds, and no step of the flow may hold more.
    Chat { attended: bool, limit: Authority },
    /// The schedule with this task id.
    Schedule(String),
    /// A trigger, with what the owner approved, and the event it starts from.
    Trigger(Box<(TriggerStart, Event)>),
}

impl FlowBy {
    fn start(&self) -> StartBy {
        match self {
            Self::Hand | Self::Chat { .. } => StartBy::Hand,
            Self::Schedule(_) => StartBy::Schedule,
            Self::Trigger(_) => StartBy::Trigger,
        }
    }

    fn attended(&self) -> bool {
        matches!(self, Self::Hand | Self::Chat { attended: true, .. })
    }
}

pub struct FlowStart {
    pub flow: String,
    pub project: String,
    pub goal: String,
    /// The conversation it is filed under, and told about.
    pub origin_session: Option<String>,
    pub by: FlowBy,
}

/// When the next start is allowed, when the hour before `now` has `max` of them.
fn free_at(mut starts: Vec<DateTime<Utc>>, max: usize, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let hour = Duration::hours(1);
    starts.retain(|at| *at + hour > now);
    starts.sort_unstable_by(|a, b| b.cmp(a));
    starts.get(max - 1).map(|at| *at + hour)
}

/// What is a task's or a pipeline's and not a flow's (flows.md section 2.7).
pub(in crate::workflow) fn not_for_a_flow(run: &Run, what: &str) -> Result<(), EngineError> {
    match &run.flow {
        Some(_) => Err(EngineError::Conflict(format!("the run is a flow's: {what}"))),
        None => Ok(()),
    }
}

impl Engine {
    pub fn set_flows(&self, flows: FlowLookup) {
        *self.flows.lock().unwrap() = Some(flows);
    }

    /// The flow of a name as its file is now.
    pub fn flow(&self, name: &str) -> Result<FlowDefinition, EngineError> {
        let lookup = self.flows.lock().unwrap().clone().ok_or_else(|| EngineError::Invalid("there are no flows in this process".into()))?;
        lookup(name).map_err(EngineError::NotFound)
    }

    /// Start a flow. Everything a run's start is checked for is checked here too: it is the same function.
    pub async fn start_flow(self: &Arc<Self>, req: FlowStart) -> Result<Run, EngineError> {
        let def = self.flow(&req.flow)?;
        self.check_flow(&def)?;
        // Said at the save of the schedule or the trigger too; the file may have changed since.
        if let Some(why) = def.not_started_by(req.by.start()) {
            return Err(EngineError::Invalid(why));
        }
        if let Some(why) = self.skill_gone(&def, &req.project) {
            return Err(EngineError::Invalid(why));
        }
        let attended = req.by.attended();
        // What was approved for a run nobody watches; a schedule starts the flow as it is at its time, and it stays that.
        let (mut schedule, mut trigger, mut event, mut approved) = (None, None, None, None);
        match req.by {
            FlowBy::Hand => {}
            FlowBy::Chat { attended, limit } => {
                if let Some(why) = self.flow_outside(&def, &limit) {
                    return Err(EngineError::Invalid(why));
                }
                approved = (!attended).then(|| self.flow_parts(&def));
            }
            FlowBy::Schedule(task) => {
                approved = Some(self.flow_parts(&def));
                schedule = Some(task);
            }
            FlowBy::Trigger(t) => {
                approved = Some(t.0.approved.parts.clone());
                (trigger, event) = (Some(t.0), Some(t.1));
            }
        }
        let start = StartRequest { workflow: def.name.clone(), project: req.project, goal: req.goal, origin_session: req.origin_session, ticket: None, models: Default::default(), schedule, attended, desk: false, trigger, event };
        self.start_inner_on(start, None, None, None, None, Extra::Flow(Box::new((def, approved)))).await
    }

    /// The first step of `def` that holds more than `limit`, as the refusal that names it: its own workers, and those of the workflows it starts.
    pub fn flow_outside(&self, def: &FlowDefinition, limit: &Authority) -> Option<String> {
        let own = self.worker_outside(&def.as_run_definition(), limit).map(|why| why.replacen("of workflow", "of the flow", 1));
        own.or_else(|| {
            def.nodes.iter().find_map(|n| match n {
                Node::Workflow { workflow, .. } => self.worker_outside(&(self.definitions)(workflow).ok()?, limit),
                Node::Tool { tool, .. } => self.tool_outside(n.id(), tool, limit),
                Node::Skill { skill, .. } => (limit.left_out.contains("skills") || limit.left_out_skills.contains(skill)).then(|| format!("not started: the node '{}' uses the skill `{skill}`, which this conversation leaves out", n.id())),
                _ => None,
            })
        })
    }

    /// A tool node is no way to a tool that the conversation does not have.
    fn tool_outside(&self, id: &str, tool: &str, limit: &Authority) -> Option<String> {
        let group = crate::tools::group_of(tool);
        let has = limit.groups.as_ref().is_none_or(|g| g.contains(group)) && !limit.left_out.contains(group);
        let writes = limit.read_only && self.agent.tools().get(tool).is_none_or(|t| !t.contract().read_only);
        (!has || writes).then(|| format!("not started: the node '{id}' calls `{tool}`, which this conversation does not have"))
    }

    /// The rules of a definition, again at the start: a file may have changed, or a profile or workflow it names may be gone.
    fn check_flow(&self, def: &FlowDefinition) -> Result<(), EngineError> {
        let profile = |kind: Kind, name: &str| match kind {
            Kind::Subagent => (self.profiles)(name).is_some(),
            Kind::Coder => self.agent.coder_profile(name).is_some(),
        };
        let workflow = |name: &str| (self.definitions)(name).map_err(|_| format!("there is no workflow `{}`", super::check::shown(name)));
        def.check(&Known { profile: &profile, workflow: &workflow, tool: &|name, args| self.flow_tool_problem(name, args, None), skill: &|name| self.flow_skill(name, None).is_some() }).map_err(EngineError::Invalid)
    }

    /// Refuse a start of a flow too many in an hour, counted from the runs, so a restart does not reset it. The two kinds of start are counted
    /// apart: what nobody watches never uses up the owner's own.
    pub(in crate::workflow) fn check_starts(&self, name: &str, attended: bool) -> Result<(), EngineError> {
        let now = Utc::now();
        let starts = self.list(None).iter().filter(|r| r.workflow == name && r.flow.as_ref().is_some_and(|f| f.attended == attended)).map(|r| r.created_at).collect();
        let (max, how) = if attended { (MAX_STARTS_BY_HAND, "by hand") } else { (MAX_STARTS_UNATTENDED, "with nobody there") };
        match free_at(starts, max, now) {
            None => Ok(()),
            Some(at) => Err(EngineError::Conflict(format!("the flow {name} was started {max} times {how} in the last hour: wait until {}", crate::workflow::park::when(at, now)))),
        }
    }

    /// The owner presses a button of a node that asks. `since`: of the question the owner read, so an answer never lands on a later one.
    pub fn answer_node(&self, id: &str, node: &str, button: &str, since: DateTime<Utc>) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        let answered = self.modify(id, |run| {
            let state = run.state;
            let Some(flow) = run.flow.as_mut() else { return Err(EngineError::Conflict("the run is not a flow's: it has no nodes".into())) };
            let Some(now) = flow.node(node).cloned() else { return Err(EngineError::NotFound(format!("no node '{}' in this run", super::check::shown(node)))) };
            let Some(ask) = now.ask else { return Err(EngineError::Conflict(format!("the node `{node}` does not wait for an answer"))) };
            if state != RunState::Working {
                return Err(EngineError::Conflict(format!("the run is {}: continue it first", state.word())));
            }
            if ask.since != since {
                return Err(EngineError::Conflict(format!("the node `{node}` asks something else by now: read its question again, then answer")));
            }
            if !ask.buttons.iter().any(|b| b == button) {
                return Err(EngineError::Invalid(format!("button: one of {}", ask.buttons.join(", "))));
            }
            match ask.kind {
                AskKind::Wait => {
                    let next = flow.way(button, "").map_err(EngineError::Conflict);
                    // An edge that was taken too often ends the run, and the walker says so.
                    let output = Output::new(true, button).with("button", button);
                    match next {
                        Ok(next) => {
                            flow.step(button, output, "", &next, Utc::now());
                            let round = flow.now().map_or(1, |n| n.rounds);
                            if let Some(t) = run.tasks.iter_mut().find(|t| t.id == next) {
                                super::walk::enter(t, round);
                            }
                            Ok(None)
                        }
                        Err(EngineError::Conflict(reason)) => Ok(Some(reason)),
                        Err(e) => Err(e),
                    }
                }
                AskKind::Held => {
                    if let Some(n) = flow.node_mut(node) {
                        n.ask = None;
                        n.state = NodeState::Running;
                        n.owner_there = true;
                    }
                    // What its stopped worker asked has no one to hear the answer: the new one asks again.
                    for q in run.questions.iter_mut().filter(|q| q.task == node && q.state != QuestionState::Answered) {
                        q.state = QuestionState::Answered;
                        q.answer = Some("not answered: the step started again".into());
                    }
                    Ok(None)
                }
            }
        })??;
        if let Some(reason) = answered {
            let cancel = cell.cancel.lock().unwrap().clone();
            self.end_flow(id, RunState::Failed, &reason, &cancel);
        }
        cell.wake.notify_one();
        self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))
    }

    /// The run of the session `run_session`, when it is an unattended flow's (or one such a flow started) and may not ask now.
    pub fn unattended_flow_of(&self, run_session: &str) -> Option<String> {
        let run = self.list(None).into_iter().find(|r| r.run_session == run_session)?;
        self.unattended_parent(&run).map(|_| run.id)
    }

    /// Whether `session` is a worker, or below one, of an unattended flow or of a run such a flow started.
    pub(in crate::workflow) fn works_unattended(&self, session: &str) -> bool {
        self.owner_of(session).and_then(|(run, ..)| self.get(&run)).is_some_and(|run| self.unattended_parent(&run).is_some())
    }

    /// The flow's run whose node of now may not ask, for `run` itself or the run that started it.
    fn unattended_parent(&self, run: &Run) -> Option<Run> {
        let top = match (&run.flow, &run.parent_run) {
            (Some(_), _) => run.clone(),
            (None, Some(parent)) => self.get(parent)?,
            (None, None) => return None,
        };
        top.flow.as_ref().is_some_and(|f| !f.may_ask()).then_some(top)
    }

    /// Something in the run `run_id` would ask the owner. `true`: it is an unattended flow's (or one it started), so the node is held: its
    /// worker is stopped, or the run it started paused, and nothing goes on until the owner says so.
    pub fn hold_unattended(&self, run_id: &str, why: &str) -> bool {
        let Some(run) = self.get(run_id) else { return false };
        let Some(top) = self.unattended_parent(&run).filter(|t| !t.state.is_final()) else { return false };
        // Its own worker, or the run it started.
        let sub = run.flow.is_none().then(|| run.id.clone());
        self.hold_node(&top.id, sub.as_ref().map(|_| &run), why);
        let Some(engine) = self.me.upgrade() else { return true };
        tokio::spawn(async move {
            match sub {
                Some(sub) => drop(engine.pause_one(&sub).await),
                None => engine.cancel_workers(&top.id).await,
            }
        });
        true
    }

    /// The node of now stands as `held`. `false`: the run does not work any more.
    pub(super) fn hold_node(&self, id: &str, sub: Option<&Run>, why: &str) -> bool {
        let text = format!("{why}, and nobody was there to be asked. Continue starts this step again with you there.");
        let held = self.modify(id, |run| {
            let (working, flow) = (run.state == RunState::Working, run.flow.as_mut());
            let flow = flow.filter(|f| working && !f.may_ask())?;
            let current = flow.current.clone();
            let n = flow.node_mut(&current)?;
            // A run that an earlier round started has no say about this one.
            if sub.is_some_and(|s| s.parent_node.as_deref() != Some(&current) || n.run.as_ref().is_some_and(|r| *r != s.id)) {
                return None;
            }
            if n.ask.is_some() {
                return Some(false);
            }
            n.ask = Some(Ask { kind: AskKind::Held, text: text.clone(), buttons: vec![CONTINUE.into()], since: Utc::now() });
            n.state = NodeState::NeedsOwner;
            Some(true)
        });
        match held {
            Ok(Some(new)) => {
                if new {
                    self.needs_owner(id, &text);
                    if let Ok(cell) = self.cell(id) {
                        cell.wake.notify_one();
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// The run a flow's run waits for now, while it has not ended.
    pub(in crate::workflow) fn open_sub(&self, run: &Run) -> Option<Run> {
        let sub = run.flow.as_ref()?.now()?.run.clone()?;
        self.get(&sub).filter(|s| !s.state.is_final())
    }
}

impl Run {
    /// Something in the run waits for the owner now: its plan, its commands, a task, a question, a budget or a node.
    pub fn waits_for_owner(&self) -> bool {
        matches!(self.state, RunState::AwaitingApproval | RunState::AwaitingChecks)
            || self.tasks.iter().any(|t| t.state == TaskState::NeedsOwner || Engine::hold_of(t).is_some())
            || self.questions.iter().any(|q| q.state == QuestionState::Escalated)
            || self.flow.as_ref().is_some_and(|f| f.needs_owner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hour_of_the_starts_slides() {
        let now = Utc::now();
        let ago = |m: i64| now - Duration::minutes(m);
        assert_eq!(free_at(vec![ago(5), ago(10)], 3, now), None);
        assert_eq!(free_at(vec![ago(50), ago(5), ago(10)], 3, now), Some(ago(50) + Duration::hours(1)), "the oldest of the three leaves first");
        assert_eq!(free_at(vec![ago(60), ago(5), ago(10)], 3, now), None);
        assert_eq!(free_at(vec![ago(50), ago(40), ago(30), ago(20)], 3, now), Some(ago(40) + Duration::hours(1)));
    }
}
