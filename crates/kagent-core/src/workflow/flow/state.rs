//! Where a flow's run stands (flows.md sections 2.5, 2.6 and 2.8): the copied definition, the state and output of each node, the edges with a
//! limit, and the one step from a node to the next. Pure: what a node does is `nodes.rs`.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::definition::{FlowDefinition, Node, Op};
use super::output::{Output, Scalar};
use super::template::{Ref, Values};
use crate::workflow::model::{Run, RunState, Task, TaskState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    Waiting,
    Running,
    NeedsOwner,
    Done,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    /// A `wait_owner` node: the button is its outcome.
    Wait,
    /// The node would have asked while nobody was there: the button starts it again with the owner there.
    Held,
}

/// The one button of a held node.
pub const CONTINUE: &str = "Continue";

/// What a node asks the owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub kind: AskKind,
    pub text: String,
    pub buttons: Vec<String>,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeRun {
    pub id: String,
    pub state: NodeState,
    /// How often the run came here.
    #[serde(default)]
    pub rounds: u32,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
    /// The outcome of the last round: what its edge is named.
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub output: Option<Output>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// The run a `workflow` node started, in this round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// The owner continued this node after it was held: until it ends it may ask.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owner_there: bool,
    /// The items of a `for_each` that ended, in this round.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemRun>,
}

/// How the inner run of item `n` (from 1) ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRun {
    pub n: u32,
    pub ok: bool,
    /// The beginning of what it gave: data, like every output.
    pub text: String,
}

/// An edge with `max_rounds` and how often it was taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeRun {
    pub from: String,
    pub to: String,
    pub on: String,
    pub rounds: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowRun {
    /// The owner started it by hand (flows.md section 2.7). `false`: what would ask the owner stops the run there.
    pub attended: bool,
    /// The definition as it was when the run started.
    pub definition: FlowDefinition,
    /// The parts the owner approved with the start of a run nobody watches (flows.md sections 3.3 and 3.4): what the run uses later is compared with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<BTreeMap<String, String>>,
    /// Calls of tool nodes so far, an item's too.
    #[serde(default, skip_serializing_if = "none")]
    pub calls: u32,
    /// The node of now.
    pub current: String,
    pub nodes: Vec<NodeRun>,
    #[serde(default)]
    pub edges: Vec<EdgeRun>,
}

fn none(n: &u32) -> bool {
    *n == 0
}

/// Calls of tool nodes in one run: they use no model, so no budget counts them (flows.md section 2.7).
pub const MAX_TOOL_CALLS: u32 = 100;

impl FlowRun {
    /// One more call, when the run has one left.
    pub fn count_call(&mut self) -> bool {
        let left = self.calls < MAX_TOOL_CALLS;
        self.calls += u32::from(left);
        left
    }

    pub fn new(definition: FlowDefinition, attended: bool, now: DateTime<Utc>) -> Self {
        let blank = |n: &Node| NodeRun { id: n.id().into(), state: NodeState::Waiting, rounds: 0, started_at: None, ended_at: None, outcome: None, output: None, error: String::new(), ask: None, run: None, owner_there: false, items: Vec::new() };
        let nodes = definition.nodes.iter().map(blank).collect();
        let edges = definition.edges.iter().filter(|e| e.max_rounds.is_some()).map(|e| EdgeRun { from: e.from.clone(), to: e.to.clone(), on: e.on.clone(), rounds: 0 }).collect();
        let current = definition.start().map(|n| n.id().to_string()).unwrap_or_default();
        let mut flow = Self { attended, definition, approved: None, calls: 0, current: current.clone(), nodes, edges };
        flow.enter(&current, now);
        flow
    }

    /// The tasks of the run: one per node that does work (flows.md section 2.8). The titles are words of the definition.
    pub fn tasks(&self) -> Vec<Task> {
        let titled = |n: &Node| match n {
            Node::Worker { prompt, .. } | Node::Skill { prompt, .. } => prompt.split_whitespace().collect::<Vec<_>>().join(" "),
            Node::Check { argv, .. } => format!("run {}", crate::workflow::checks::as_line(argv)),
            Node::Workflow { workflow, .. } => format!("the workflow {workflow}"),
            Node::Tool { tool, .. } => format!("the tool {tool}"),
            Node::ForEach { node, list, .. } => format!("{node} for each of {list}"),
            _ => String::new(),
        };
        // The work of an inner node is its for_each's.
        self.definition.nodes.iter().filter(|n| n.works() && self.definition.runner_of(n.id()).is_none()).map(|n| Task::new(n.id(), crate::agent::children::cut(&titled(n), 120))).collect()
    }

    pub fn node(&self, id: &str) -> Option<&NodeRun> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut NodeRun> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn now(&self) -> Option<&NodeRun> {
        self.node(&self.current)
    }

    /// May the node of now ask the owner?
    pub fn may_ask(&self) -> bool {
        self.attended || self.now().is_some_and(|n| n.owner_there)
    }

    pub fn needs_owner(&self) -> bool {
        self.nodes.iter().any(|n| n.state == NodeState::NeedsOwner)
    }

    fn enter(&mut self, id: &str, now: DateTime<Utc>) {
        self.current = id.to_string();
        if let Some(n) = self.node_mut(id) {
            // The output of the round before stays until this one ends: a template may name it.
            *n = NodeRun { id: n.id.clone(), state: NodeState::Running, rounds: n.rounds + 1, started_at: Some(now), ended_at: None, outcome: None, output: n.output.take(), error: String::new(), ask: None, run: None, owner_there: false, items: Vec::new() };
        }
        self.inner_follows(now);
    }

    /// The node that the for_each of now runs stands as that stands.
    fn inner_follows(&mut self, now: DateTime<Utc>) {
        let Some(Node::ForEach { node, .. }) = self.definition.node(&self.current) else { return };
        let (inner, Some((state, rounds))) = (node.clone(), self.now().map(|n| (n.state, n.rounds))) else { return };
        if let Some(n) = self.node_mut(&inner) {
            let runs = state == NodeState::Running;
            (n.state, n.rounds) = (state, rounds);
            (n.started_at, n.ended_at) = if runs { (Some(now), None) } else { (n.started_at, Some(now)) };
        }
    }

    /// The edge the node of now leaves on `on`, when it may be taken once more; else why the run fails.
    pub fn way(&self, on: &str, why: &str) -> Result<String, String> {
        let from = &self.current;
        let Some(edge) = self.definition.edge(from, on) else {
            return Err(format!("the node `{from}` failed: {}", if why.is_empty() { "no reason was given" } else { why }));
        };
        let taken = self.edges.iter().find(|e| e.from == *from && e.on == on).map_or(0, |e| e.rounds);
        match edge.max_rounds {
            Some(max) if taken >= max => Err(format!("the edge `{from}` -> `{}` was taken {max} times already (max_rounds)", edge.to)),
            _ => Ok(edge.to.clone()),
        }
    }

    /// The node of now ended on `on`: its output is kept and the next node is the one of now. `why`: when it failed, in the engine's words.
    pub fn step(&mut self, on: &str, output: Output, why: &str, next: &str, now: DateTime<Utc>) {
        let from = self.current.clone();
        self.close(on, output, why, now);
        if let Some(e) = self.edges.iter_mut().find(|e| e.from == from && e.on == on) {
            e.rounds += 1;
        }
        self.enter(next, now);
    }

    fn close(&mut self, on: &str, output: Output, why: &str, now: DateTime<Utc>) {
        let current = self.current.clone();
        if let Some(n) = self.node_mut(&current) {
            // A decision that says no and a button are no failures.
            n.state = if output.ok { NodeState::Done } else { NodeState::Failed };
            n.error = if output.ok { String::new() } else { why.to_string() };
            n.outcome = Some(on.to_string());
            n.output = Some(output);
            n.ended_at = Some(now);
            n.ask = None;
            n.owner_there = false;
        }
        self.inner_follows(now);
    }

    pub fn values<'a>(&'a self, run: &'a Run) -> Values<'a> {
        let outputs: BTreeMap<&str, &Output> = self.nodes.iter().filter_map(|n| n.output.as_ref().map(|o| (n.id.as_str(), o))).collect();
        Values { goal: &run.goal, project: &run.project, outputs, item: None }
    }
}

/// A run that ended: no node of it runs, asks or is still to come. Its tasks follow.
pub(in crate::workflow) fn settle(run: &mut Run, now: DateTime<Utc>) {
    if !run.state.is_final() {
        return;
    }
    let (reason, done) = (run.reason.clone(), run.state == RunState::Done);
    let Some(flow) = run.flow.as_mut() else { return };
    for n in &mut flow.nodes {
        match n.state {
            NodeState::Running | NodeState::NeedsOwner => {
                let at_end = matches!(flow.definition.node(&n.id), Some(Node::End { .. }));
                n.state = if done || at_end { NodeState::Done } else { NodeState::Failed };
                n.error = if n.state == NodeState::Failed { reason.clone() } else { String::new() };
                n.ended_at = Some(now);
                n.ask = None;
                n.owner_there = false;
            }
            NodeState::Waiting => n.state = NodeState::Skipped,
            _ => {}
        }
    }
    for t in &mut run.tasks {
        match t.state {
            TaskState::Waiting => t.state = TaskState::Dropped,
            s if s.is_working() => {
                t.state = TaskState::Failed;
                t.error = reason.clone();
                t.ended_at = Some(now);
            }
            _ => {}
        }
    }
}

/// A decision (flows.md section 2.2). `Err`: it cannot be made, and no branch is guessed.
pub fn decide(field: &str, op: Op, value: &Scalar, values: &Values) -> Result<bool, String> {
    let r = Ref::parse(field).ok_or_else(|| format!("`{field}` is not a reference"))?;
    let got = values.get(&r).ok_or_else(|| format!("`{field}` has no value"))?;
    let numbers = || got.number().zip(value.number());
    Ok(match op {
        Op::Contains => got.text().contains(&value.text()),
        Op::Lt | Op::Gt => {
            let (a, b) = numbers().ok_or_else(|| format!("`{field}` is not a number, and `{}` compares numbers", op.word()))?;
            if op == Op::Lt { a < b } else { a > b }
        }
        // Two texts are compared as they are; a number on one side compares as a number.
        Op::Equals if matches!(got, Scalar::Number(_)) || matches!(value, Scalar::Number(_)) => numbers().map_or_else(|| got.text() == value.text(), |(a, b)| a == b),
        Op::Equals => got.text() == value.text(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::flow::{Edge, EndResult};

    fn edge(from: &str, to: &str, on: &str, max_rounds: Option<u32>) -> Edge {
        Edge { from: from.into(), to: to.into(), on: on.into(), max_rounds }
    }

    fn flow() -> FlowRun {
        let check = Node::Check { id: "t".into(), argv: vec!["./t.sh".into()], cwd: None, timeout: 5, env: vec![] };
        let def = FlowDefinition {
            name: "f".into(),
            description: "d".into(),
            budget: Default::default(),
            nodes: vec![Node::Start { id: "s".into(), by: vec![super::super::StartBy::Hand] }, check, Node::Notify { id: "n".into(), text: "x".into() }, Node::End { id: "e".into(), result: EndResult::Ok }],
            edges: vec![edge("s", "t", "ok", None), edge("t", "e", "ok", None), edge("t", "n", "failed", Some(2)), edge("n", "t", "ok", None)],
        };
        FlowRun::new(def, true, Utc::now())
    }

    #[test]
    fn a_step_keeps_the_output_counts_the_edge_and_enters_the_next_node() {
        let (mut f, now) = (flow(), Utc::now());
        assert_eq!((f.current.as_str(), f.now().unwrap().state, f.now().unwrap().rounds), ("s", NodeState::Running, 1));
        f.step("ok", Output::new(true, "goal"), "", "t", now);
        assert_eq!((f.node("s").unwrap().state, f.current.as_str()), (NodeState::Done, "t"));
        for n in 1..=2 {
            assert_eq!(f.way("failed", "it broke").unwrap(), "n");
            f.step("failed", Output::new(false, "what it printed"), "it broke", "n", now);
            assert_eq!((f.node("t").unwrap().state, f.node("t").unwrap().error.as_str(), f.edges[0].rounds), (NodeState::Failed, "it broke", n));
            f.step("ok", Output::new(true, ""), "", "t", now);
            assert_eq!(f.node("t").unwrap().output.as_ref().unwrap().text, "what it printed", "the last output stays until the next one");
        }
        assert_eq!(f.way("failed", "it broke").unwrap_err(), "the edge `t` -> `n` was taken 2 times already (max_rounds)");
        assert_eq!(f.way("ok", "").unwrap(), "e");
        f.step("ok", Output::new(true, ""), "", "e", now);
        assert_eq!(f.way("failed", "why").unwrap_err(), "the node `e` failed: why", "an outcome without an edge");
        assert_eq!(f.tasks().iter().map(|t| (t.id.as_str(), t.title.as_str())).collect::<Vec<_>>(), [("t", "run ./t.sh")]);
    }

    #[test]
    fn a_decision_compares_and_never_guesses() {
        let out = Output::new(true, "all good, 7 of 7").with("risk", 7).with("word", "7.0").with("sure", "true");
        let values = Values { goal: "g", project: "/p", outputs: BTreeMap::from([("a", &out)]), item: None };
        let ask = |field: &str, op, value: Scalar| decide(field, op, &value, &values);
        assert_eq!(ask("nodes.a.fields.risk", Op::Gt, 4.into()), Ok(true));
        assert_eq!(ask("nodes.a.fields.risk", Op::Lt, 7.into()), Ok(false));
        assert_eq!(ask("nodes.a.fields.word", Op::Equals, 7.into()), Ok(true), "a number compares as a number");
        assert_eq!(ask("nodes.a.fields.word", Op::Equals, "7".into()), Ok(false), "two texts as they are");
        assert_eq!(ask("nodes.a.fields.sure", Op::Equals, Scalar::Bool(true)), Ok(true));
        assert_eq!(ask("nodes.a.text", Op::Contains, "good".into()), Ok(true));
        assert_eq!(ask("input.goal", Op::Equals, "g".into()), Ok(true));
        assert_eq!(ask("nodes.a.fields.gone", Op::Equals, "x".into()).unwrap_err(), "`nodes.a.fields.gone` has no value");
        assert_eq!(ask("nodes.b.text", Op::Contains, "x".into()).unwrap_err(), "`nodes.b.text` has no value");
        assert_eq!(ask("nodes.a.text", Op::Gt, 1.into()).unwrap_err(), "`nodes.a.text` is not a number, and `gt` compares numbers");
    }
}
