//! The rig of the graph flows (flows.md section 2): flows as text over the rig of the workflow tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kagent_core::permission::ToolOverride;
use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::flow::{FlowBy, FlowDefinition, FlowStart, Known, NodeRun, NodeState};
use kagent_core::workflow::{DefinitionLookup, EngineError, Run};

use super::checks::chk;
use super::rig::*;

pub type Flows = Arc<Mutex<HashMap<String, String>>>;

pub struct Fl {
    pub w: Wf,
    pub flows: Flows,
}

/// The rig with no command approved. The pipeline `chk` of it has one check, `sh ok.sh`.
pub async fn fl() -> Fl {
    let w = chk("  - name: unit\n    argv: [sh, ok.sh]\n", 3, false).await;
    let flows = Flows::default();
    let (texts, lookup) = (flows.clone(), definitions(w.defs.clone()));
    w.engine.set_flows(Arc::new(move |name: &str| {
        let text = texts.lock().unwrap().get(name).cloned().ok_or_else(|| format!("no flow '{name}'"))?;
        parsed(&text, name, &lookup)
    }));
    Fl { w, flows }
}

/// A flow as the rig reads it: any tool and any skill passes here, so that what refuses one in a test is the engine.
pub fn parsed(text: &str, name: &str, lookup: &DefinitionLookup) -> Result<FlowDefinition, String> {
    FlowDefinition::parse(text, name, &Known { profile: &known_profile, workflow: &|n: &str| lookup(n), tool: &|_, _| None, skill: &|_| true })
}

/// `nodes` and `edges` as lines without their dash.
pub fn text(head: &str, nodes: &[&str], edges: &[&str]) -> String {
    let lines = |items: &[&str]| items.iter().map(|i| format!("  - {{{i}}}\n")).collect::<String>();
    format!("name: f\ndescription: d\n{head}nodes:\n{}edges:\n{}", lines(nodes), lines(edges))
}

/// A flow that starts a run has a run budget.
pub const BUDGET: &str = "budget:\n  run: {requests: 500}\n";

pub const WORKER: &str = "worker: {kind: subagent, profile: implementer}";

impl Fl {
    pub fn put(&self, head: &str, nodes: &[&str], edges: &[&str]) {
        self.flows.lock().unwrap().insert("f".into(), text(head, nodes, edges));
    }

    pub async fn try_start(&self, attended: bool, origin: Option<&str>) -> Result<Run, EngineError> {
        // With nobody there a schedule starts it, and its start node has to allow that.
        if !attended {
            if let Some(text) = self.flows.lock().unwrap().get_mut("f").filter(|t| !t.contains("kind: start, by:")) {
                *text = text.replacen("kind: start", "kind: start, by: [hand, schedule]", 1);
            }
        }
        self.start_by(if attended { FlowBy::Hand } else { FlowBy::Schedule("task_fl_f".into()) }, origin).await
    }

    pub async fn start_by(&self, by: FlowBy, origin: Option<&str>) -> Result<Run, EngineError> {
        self.w.engine.start_flow(FlowStart { flow: "f".into(), project: self.w.project.to_string_lossy().to_string(), goal: "build it".into(), origin_session: origin.map(str::to_string), by }).await
    }

    /// The flow as its file says now.
    pub fn definition(&self) -> FlowDefinition {
        let (text, lookup) = (self.flows.lock().unwrap()["f"].clone(), definitions(self.w.defs.clone()));
        parsed(&text, "f", &lookup).unwrap()
    }

    pub async fn start(&self) -> Run {
        self.try_start(true, None).await.unwrap()
    }

    pub fn node(&self, id: &str, node: &str) -> NodeRun {
        self.w.run(id).flow.unwrap().node(node).unwrap().clone()
    }

    pub async fn until_node(&self, id: &str, node: &str, state: NodeState) -> NodeRun {
        until_said(10, || format!("node {node} is {state:?}: {:?}", self.w.run(id)), || self.node(id, node).state == state).await;
        self.node(id, node)
    }

    /// A tool of the rig asks, or is refused, whatever the mode says.
    pub fn tool_is(&self, tool: &str, how: ToolOverride) {
        self.w.agent.permissions().set_overrides([(tool.to_string(), how)].into());
    }

    pub fn cards(&self) -> usize {
        self.w.events.lock().unwrap().iter().filter(|e| matches!(e, AgentEvent::ApprovalRequested(_))).count()
    }

    /// How often a stand-in tool ran.
    pub fn ran(&self, tool: &str) -> usize {
        self.w.spans.lock().unwrap().entries.iter().filter(|(name, ..)| *name == tool).count()
    }

    /// The owner presses `button` of the question `node` asks now.
    pub fn press(&self, id: &str, node: &str, button: &str) -> Result<Run, EngineError> {
        let since = self.w.run(id).flow.unwrap().node(node).and_then(|n| n.ask.as_ref().map(|a| a.since)).unwrap_or_else(chrono::Utc::now);
        self.w.engine.answer_node(id, node, button, since)
    }

    /// What the worker of `node` was asked, at each request.
    pub fn asked(&self, node: &str) -> Vec<String> {
        self.w.model.of(&tag(node)).iter().map(|s| s.users.join("\n")).collect()
    }
}

pub fn tag(node: &str) -> String {
    format!("Step {node} of f")
}
