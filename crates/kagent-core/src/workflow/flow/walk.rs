//! The walker (flows.md section 2.5): the driver of a flow's run. One node at a time: it runs the node of now, keeps its output and follows the
//! edge of its outcome, until an end, a stop, a pause, or a node that stands until something changes. What a node does is `nodes.rs`.

use std::sync::Arc;

use chrono::Utc;
use tokio_util::sync::CancellationToken;

use super::definition::{EndResult, Node};
use super::output::Output;
use super::state::{decide, Ask, AskKind, NodeState};
use crate::protocol::AgentEvent;
use crate::workflow::engine::Engine;
use crate::workflow::model::{Run, RunState, Task, TaskState};
use crate::workflow::usage::Totals;

/// What one look at a node came to.
pub(super) enum Ran {
    /// It ended on this outcome. `why`: when it failed, in the engine's own words, never a word of the output (flows.md section 2.4). `used`:
    /// what a run it started used.
    Ended { on: String, output: Output, why: String, used: Option<Totals> },
    /// The run reached an end, or cannot go on.
    Finish(RunState, String),
    /// Nothing to do until something changes.
    Stands,
    /// The record changed: look again.
    Again,
    /// The run was stopped or paused.
    Gone,
}

impl Ran {
    pub(super) fn ok(output: Output) -> Self {
        Self::Ended { on: "ok".into(), output, why: String::new(), used: None }
    }

    /// `why` is said everywhere, so it is the engine's own.
    pub(super) fn failed(why: &str) -> Self {
        Self::failed_with(why, why)
    }

    /// It failed, and `said` is text of a worker or a provider: that stays in the output.
    pub(super) fn failed_with(why: &str, said: &str) -> Self {
        Self::Ended { on: "failed".into(), output: Output::new(false, said), why: why.into(), used: None }
    }

    pub(super) fn broken(why: String) -> Self {
        Self::Finish(RunState::Failed, why)
    }
}

/// The task of a node that starts (again).
pub(super) fn enter(t: &mut Task, round: u32) {
    t.state = TaskState::Implementing;
    t.round = round;
    t.started_at = Some(Utc::now());
    t.ended_at = None;
    t.error.clear();
    t.after_limit = false;
    t.resume_line = None;
    t.auto_retries = 0;
}

impl Engine {
    pub(in crate::workflow) async fn walk(self: &Arc<Self>, id: &str, cancel: &CancellationToken) {
        let Ok(cell) = self.cell(id) else { return };
        // A run that a node started and that is paused is continued when this walker comes to it, not when the owner paused it meanwhile.
        let mut entering = true;
        loop {
            if cancel.is_cancelled() {
                return;
            }
            let wake = self.wake_due(id, cancel);
            let Some(run) = self.get(id) else { return };
            let Some(flow) = run.flow.clone() else { return };
            let (Some(node), Some(now)) = (flow.definition.node(&flow.current).cloned(), flow.now()) else {
                self.end_flow(id, RunState::Failed, &format!("there is no node `{}`", flow.current), cancel);
                return;
            };
            let parked = run.task(node.id()).is_some_and(|t| t.state == TaskState::Parked);
            let stands = match run.state {
                RunState::AwaitingChecks => true,
                RunState::Working | RunState::Parked if parked => {
                    self.settle_parked(id, cancel);
                    true
                }
                RunState::Working => now.ask.is_some(),
                _ => return,
            };
            if stands {
                entering = true;
            } else {
                match self.run_node(&run, &node, entering, cancel).await {
                    Ran::Ended { on, output, why, used } => {
                        if !self.leave(id, &node, &on, (output, &why), used, cancel) {
                            return;
                        }
                        entering = true;
                        continue;
                    }
                    Ran::Finish(state, reason) => {
                        self.end_flow(id, state, &reason, cancel);
                        return;
                    }
                    Ran::Again => continue,
                    Ran::Gone => return,
                    Ran::Stands => entering = false,
                }
            }
            let delay = wake.map(|at| (at - self.now()).to_std().unwrap_or_default().min(self.config().park_chunk));
            tokio::select! {
                _ = cell.wake.notified() => {}
                _ = cancel.cancelled() => return,
                _ = async { match delay { Some(d) => tokio::time::sleep(d).await, None => std::future::pending::<()>().await } } => {}
            }
        }
    }

    /// Run the node of now, or look at what it waits for.
    async fn run_node(self: &Arc<Self>, run: &Run, node: &Node, entering: bool, cancel: &CancellationToken) -> Ran {
        let Some(flow) = run.flow.as_ref() else { return Ran::Gone };
        let values = flow.values(run);
        match node {
            Node::Start { .. } => Ran::ok(Output::new(true, &run.goal)),
            Node::End { result: EndResult::Ok, .. } => Ran::Finish(RunState::Done, String::new()),
            Node::End { id, .. } => Ran::broken(format!("the flow ended at `{id}`")),
            Node::Decision { id, field, op, value } => match decide(field, *op, value, &values) {
                Ok(yes) => {
                    let word = if yes { "yes" } else { "no" };
                    Ran::Ended { on: word.into(), output: Output::new(true, word).with("answer", word), why: String::new(), used: None }
                }
                Err(why) => Ran::broken(format!("the decision `{id}` cannot be made: {why}")),
            },
            Node::Notify { id, text } => match (values.for_owner(text), values.for_model(text), values.for_notice(text)) {
                (Ok(owner), Ok(model), Ok(notice)) => {
                    self.agent.emit(AgentEvent::keyed_notice("info", format!("Run \"{}\": {notice}", run.title), format!("run:{}:node:{id}", run.id)));
                    self.tell_origin(run, &format!("[Run {} \"{}\" says] {model}", run.id, run.title));
                    Ran::ok(Output::new(true, &owner))
                }
                (Err(why), ..) | (_, Err(why), _) | (.., Err(why)) => Ran::broken(format!("the node `{id}`: {why}")),
            },
            Node::WaitOwner { id, text, buttons } => match (values.for_owner(text), values.for_model(text), values.for_notice(text)) {
                (Ok(owner), Ok(model), Ok(notice)) => {
                    if !self.ask_owner(&run.id, AskKind::Wait, &owner, buttons.clone(), cancel) {
                        return Ran::Gone;
                    }
                    self.agent.emit(AgentEvent::keyed_notice("warn", format!("Run \"{}\" needs you: {notice} ({})", run.title, buttons.join(" / ")), format!("run:{}:owner", run.id)));
                    self.tell_origin(run, &format!("[Run {} \"{}\" needs the owner at the step {id}] {model}", run.id, run.title));
                    Ran::Again
                }
                (Err(why), ..) | (_, Err(why), _) | (.., Err(why)) => Ran::broken(format!("the node `{id}`: {why}")),
            },
            Node::Worker { id, prompt, .. } | Node::Skill { id, prompt, .. } => self.worker_node(run, flow, node, (id, prompt), cancel).await,
            Node::Tool { id, tool, args } => self.tool_node(run, flow, id, (tool, args), cancel).await,
            Node::ForEach { id, list, node, parallel } => self.for_each_node(run, flow, (id, list, node, *parallel), cancel).await,
            Node::Conversation { id, to, title, text } => self.conversation_node(run, flow, (id, *to, title.as_deref(), text), cancel).await,
            Node::Check { id, .. } => self.check_node(run, flow, id, node, cancel).await,
            Node::Workflow { id, workflow, goal } => self.workflow_node(run, flow, (id, workflow, goal), entering, cancel).await,
        }
    }

    /// The node of now stands until the owner answers. `false`: the run was stopped or paused, or the node asks already.
    pub(super) fn ask_owner(&self, id: &str, kind: AskKind, text: &str, buttons: Vec<String>, cancel: &CancellationToken) -> bool {
        let ask = Ask { kind, text: text.to_string(), buttons, since: Utc::now() };
        self.modify_if(id, Some(cancel), |run| {
            let Some(flow) = run.flow.as_mut() else { return false };
            let current = flow.current.clone();
            let Some(n) = flow.node_mut(&current).filter(|n| n.ask.is_none()) else { return false };
            n.ask = Some(ask);
            n.state = NodeState::NeedsOwner;
            true
        })
        .ok()
        .flatten()
        .unwrap_or(false)
    }

    /// The node ended on `on`: its output, its task and the step to the next node are one write. `false`: the run is over or was stopped.
    fn leave(&self, id: &str, node: &Node, on: &str, (output, why): (Output, &str), used: Option<Totals>, cancel: &CancellationToken) -> bool {
        let now = Utc::now();
        let why = crate::workflow::attempts::clean(why);
        let left = self.modify_if(id, Some(cancel), |run| {
            if let Some(used) = &used {
                run.usage.merge(used);
            }
            let Some(flow) = run.flow.as_mut() else { return Err("the flow is gone".to_string()) };
            // Held meanwhile: what the node gave is not taken, it starts again when the owner continues it.
            if flow.current != node.id() || flow.now().is_some_and(|n| n.ask.is_some()) {
                return Ok(());
            }
            let next = match flow.way(on, &why) {
                Ok(next) => next,
                Err(reason) => {
                    if let Some(n) = flow.node_mut(node.id()) {
                        n.output = Some(output);
                    }
                    return Err(reason);
                }
            };
            let ok = output.ok;
            flow.step(on, output, &why, &next, now);
            let round = flow.now().map_or(1, |n| n.rounds);
            if let Some(t) = run.tasks.iter_mut().find(|t| t.id == node.id()) {
                t.state = if ok { TaskState::Done } else { TaskState::Failed };
                t.error = why.clone();
                t.ended_at = Some(now);
                t.close_attempt(if ok { "done" } else { "failed" }, &why, false, now);
            }
            if let Some(t) = run.tasks.iter_mut().find(|t| t.id == next) {
                enter(t, round);
            }
            Ok(())
        });
        match left {
            Ok(Some(Ok(()))) => true,
            Ok(Some(Err(reason))) => {
                self.end_flow(id, RunState::Failed, &reason, cancel);
                false
            }
            _ => false,
        }
    }

    pub(super) fn end_flow(&self, id: &str, state: RunState, reason: &str, cancel: &CancellationToken) {
        let Some(run) = self.get(id) else { return };
        if let Some(flow) = &run.flow {
            let report = format!("{}{}", super::report::text(&run, flow, reason), self.rule_lines(&run));
            let _ = self.modify_if(id, Some(cancel), |r| r.report = report);
        }
        self.end_run(id, state, reason, cancel);
    }
}
