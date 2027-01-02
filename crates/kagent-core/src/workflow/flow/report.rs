//! The words about a flow's run (flows.md section 2.8): its outcome in one sentence and the report when it ends. Nothing here says that
//! something was reviewed: no step of a flow is.

use super::state::{FlowRun, NodeState};
use super::{FlowDefinition, Node, Output, Place};
use crate::agent::children::{cut, cut_marked};
use crate::workflow::model::Run;

fn kind_word(node: &Node) -> &'static str {
    match node {
        Node::Start { .. } => "start",
        Node::Workflow { .. } => "workflow",
        Node::Worker { .. } => "worker",
        Node::Skill { .. } => "skill",
        Node::Tool { .. } => "tool",
        Node::ForEach { .. } => "for each",
        Node::Conversation { .. } => "conversation",
        Node::Check { .. } => "check",
        Node::Decision { .. } => "decision",
        Node::WaitOwner { .. } => "question to the owner",
        Node::Notify { .. } => "notice",
        Node::End { .. } => "end",
    }
}

/// One line of an output: words of a worker or a command, cut.
fn line_of(output: &Output) -> String {
    cut(&crate::fence::defuse_marks(&output.text.split_whitespace().collect::<Vec<_>>().join(" ")), 400).to_string()
}

impl FlowDefinition {
    /// Every step that does something, its texts through `short` (the text, and how many characters the summary of a card has room for).
    fn steps(&self, short: &dyn Fn(&str, usize) -> String) -> Vec<String> {
        self.nodes
            .iter()
            .filter_map(|n| {
                let what = match n {
                    Node::Worker { worker, model, .. } => format!("{}{}", worker.profile, model.as_deref().map(|m| format!(", {m}")).unwrap_or_default()),
                    Node::Skill { worker, skill, model, .. } => format!("{skill} by {}{}", worker.profile, model.as_deref().map(|m| format!(", {m}")).unwrap_or_default()),
                    // With its arguments: a yes is a yes to them too.
                    Node::Tool { tool, args, .. } => format!("{tool} {}", short(&serde_json::Value::Object(args.clone()).to_string(), 200)),
                    Node::Workflow { workflow, .. } => workflow.clone(),
                    Node::ForEach { list, node, .. } => format!("item of {list}: {node}"),
                    Node::Conversation { to, title, .. } => match to {
                        Place::New => format!("new: {}", short(title.as_deref().unwrap_or_default(), 60)),
                        Place::Origin => "this one".into(),
                    },
                    Node::Check { argv, .. } => format!("`{}`", short(&crate::workflow::checks::as_line(argv), 120)),
                    _ => return None,
                };
                Some(format!("{} ({} {what})", n.id(), kind_word(n)))
            })
            .collect()
    }

    /// What `flow_run` asks the owner: the flow, the project, the goal and every step that does something.
    pub fn card(&self, project: &str, goal: &str) -> String {
        let steps = self.steps(&cut_marked);
        let steps = if steps.is_empty() { "no step that does work".into() } else { steps.join(", ") };
        format!("start the flow {} in {} for: {}. Steps: {steps}", self.name, project.rsplit('/').next().unwrap_or(project), cut_marked(goal, 100))
    }

    /// The same whole, for the card's preview: a yes is a yes to every word of it.
    pub fn card_whole(&self, project: &str, goal: &str) -> String {
        let steps: String = self.steps(&|text, _| text.to_string()).iter().map(|s| format!("\n- {s}")).collect();
        format!("{}\n\nSteps:{steps}", crate::workflow::report::whole_goal(project, goal))
    }
}

impl FlowRun {
    /// How the run stands or ended, from its nodes.
    pub fn outcome_words(&self) -> String {
        let count = |s: NodeState| self.nodes.iter().filter(|n| n.state == s).count();
        let mut parts = vec![format!("{} of {} steps done", count(NodeState::Done), self.nodes.len())];
        for (state, word) in [(NodeState::Failed, "failed"), (NodeState::Skipped, "not reached"), (NodeState::NeedsOwner, "waiting for the owner")] {
            if count(state) > 0 {
                parts.push(format!("{} {word}", count(state)));
            }
        }
        format!("the flow stands at `{}`: {}. No step of a flow is reviewed by KAgent.", self.current, parts.join(", "))
    }
}

/// The report of a flow's run that ends with `reason`.
pub(super) fn text(run: &Run, flow: &FlowRun, reason: &str) -> String {
    let mut out = format!("Run {} of the flow {}.{}\n", run.id, run.workflow, if reason.is_empty() { String::new() } else { format!(" {reason}") });
    out.push_str(&crate::workflow::report::usage_lines(run, "Usage"));
    out.push_str(&crate::workflow::report::budget_lines(run));
    out.push_str("\nSteps:\n");
    for n in flow.nodes.iter().filter(|n| n.rounds > 0 && flow.definition.runner_of(&n.id).is_none()) {
        let Some(node) = flow.definition.node(&n.id) else { continue };
        let (now, rounds) = (n.id == flow.current, if n.rounds > 1 { format!(", {} rounds", n.rounds) } else { String::new() });
        let state = match (n.state, &n.outcome) {
            (_, Some(on)) => on.clone(),
            _ if now => "the last step".into(),
            _ => "not ended".into(),
        };
        out.push_str(&format!("- {} ({}): {state}{rounds}\n", n.id, kind_word(node)));
        if let Some(o) = n.output.as_ref().filter(|o| node.works() && !o.text.trim().is_empty()) {
            out.push_str(&format!("    {}\n", line_of(o)));
        }
    }
    let mut files: Vec<&str> = run.tasks.iter().flat_map(|t| t.changed_files.iter().map(String::as_str)).collect();
    files.sort_unstable();
    files.dedup();
    if !files.is_empty() {
        out.push_str(&format!("\nFiles changed: {}\n", files.join(", ")));
    }
    out
}
