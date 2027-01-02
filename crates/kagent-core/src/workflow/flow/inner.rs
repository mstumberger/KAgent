//! The one node a `for_each` runs (flows.md section 3.7): who runs it, what may be one, and the list it is run over. And the pipeline definition
//! made from a flow for the code that reads a run's definition.

use super::check::{at, shown};
use super::definition::{FlowDefinition, Node};
use super::output::{Item, MAX_ITEMS, MAX_ITEM_CHARS};
use super::state::FlowRun;
use super::template::{refs_of, Ref};
use crate::workflow::checks::CheckCommand;
use crate::workflow::definition::{Definition, ForEach, Role, Step};

/// Inner runs at one time.
pub const MAX_PARALLEL: u32 = 4;

impl FlowDefinition {
    /// The `for_each` that runs `id`, when one does.
    pub fn runner_of(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| matches!(n, Node::ForEach { node, .. } if node == id))
    }

    /// The lists that a `for_each` reads of `id`, each once.
    pub fn wanted_lists(&self, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        for n in &self.nodes {
            if let Node::ForEach { list, .. } = n {
                match Ref::parse(list) {
                    Some(Ref::Field(node, field)) if node == id && !out.contains(&field) => out.push(field),
                    _ => {}
                }
            }
        }
        out
    }

    pub(super) fn check_inner(&self) -> Result<(), String> {
        for (i, n) in self.nodes.iter().enumerate() {
            let Node::ForEach { list, node, parallel, .. } = n else { continue };
            let at = at(n);
            let Some(inner) = self.node(node) else { return Err(format!("{at}: there is no node `{}` to run", shown(node))) };
            if !matches!(inner, Node::Worker { .. } | Node::Check { .. } | Node::Tool { .. }) {
                return Err(format!("{at}: it runs a worker, a check or a tool node, and `{node}` is none of them"));
            }
            if self.nodes[..i].iter().any(|o| matches!(o, Node::ForEach { node: other, .. } if other == node)) {
                return Err(format!("{at}: another for_each runs `{node}` already"));
            }
            if let Some(e) = self.edges.iter().find(|e| e.from == *node || e.to == *node) {
                return Err(format!("edge `{}` -> `{}`: `{node}` is run by the for_each `{}`, so no edge touches it", shown(&e.from), shown(&e.to), n.id()));
            }
            if !(1..=MAX_PARALLEL).contains(parallel) {
                return Err(format!("{at}: `parallel` is 1 to {MAX_PARALLEL}, not {parallel}"));
            }
            let Some(Ref::Field(from, _)) = Ref::parse(list) else { return Err(format!("{at}: `list` is nodes.<id>.fields.<name>, not `{}`", shown(list))) };
            match self.node(&from) {
                None => return Err(format!("{at}: `{list}` names a node that does not exist")),
                Some(Node::Worker { .. } | Node::Skill { .. }) if self.before(n.id()).contains(from.as_str()) => {}
                Some(Node::Worker { .. } | Node::Skill { .. }) => return Err(format!("{at}: `{list}`: node `{from}` never runs before it")),
                Some(_) => return Err(format!("{at}: `{list}`: only a worker or a skill node gives a list, and `{from}` is neither")),
            }
        }
        Ok(())
    }

    /// `{{item}}` stands only in the prompt of the worker a `for_each` runs, and a list is no value of a text.
    pub(super) fn check_items(&self, n: &Node) -> Result<(), String> {
        for r in refs_of(n) {
            match &r {
                Ref::Item if !matches!(n, Node::Worker { .. }) || self.runner_of(n.id()).is_none() => {
                    return Err(format!("{}: `{{{{item}}}}` is known only to the worker that a for_each runs", at(n)));
                }
                Ref::Field(id, name) if self.wanted_lists(id).contains(name) => {
                    return Err(format!("{}: `nodes.{id}.fields.{name}` is the list of a for_each, and no value of a text or a decision", at(n)));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The pipeline definition of a flow's run (flows.md section 2.8): a step per worker or skill node with the node's id (the worker of
    /// a `for_each` with the id of that, whose task it works on), the commands of the check
    /// nodes (the same command once), the budget. Never saved as a workflow, and not one: a workflow has one implementer step.
    pub fn as_run_definition(&self) -> Definition {
        let steps = self.nodes.iter().filter(|n| self.runner_of(n.id()).is_none()).filter_map(|n| {
            let (worker, model) = match n {
                Node::ForEach { node, .. } => self.node(node)?.worker()?,
                _ => n.worker()?,
            };
            Some(Step {
                id: n.id().to_string(),
                role: Role::Implementer,
                worker: Some(worker.clone()),
                model: model.cloned(),
                gate: None,
                for_each: Some(ForEach::Task),
                parallel: None,
                on_changes: None,
                r#do: None,
                output: None,
                isolation: None,
                budget: Default::default(),
                hard: None,
                write_set: None,
                commit: None,
                remote: None,
                protect: Vec::new(),
            })
        });
        let mut checks: Vec<CheckCommand> = Vec::new();
        for c in self.nodes.iter().filter_map(Node::command) {
            if !checks.iter().any(|o| o.hash() == c.hash()) {
                checks.push(c);
            }
        }
        Definition { name: self.name.clone(), description: self.description.clone(), steps: steps.collect(), checks, budget: self.budget, team: Vec::new(), per_node: true }
    }
}

impl FlowRun {
    /// The node that gave `list` and its items. `Err`: why there is nothing to run, in the engine's words: an item is never said there.
    pub(super) fn items(&self, list: &str) -> Result<(String, Vec<String>), String> {
        let Some(Ref::Field(from, name)) = Ref::parse(list) else { return Err(format!("`{}` is no list", shown(list))) };
        let Some(items) = self.node(&from).and_then(|n| n.output.as_ref()).and_then(|o| o.lists.get(&name)) else {
            return Err(format!("the answer of `{from}` has no list `{name}`"));
        };
        if items.len() > MAX_ITEMS {
            return Err(format!("the list `{name}` of `{from}` has more than {MAX_ITEMS} items"));
        }
        let good = |item: &Item| item.as_ref().filter(|t| !t.trim().is_empty() && t.chars().count() <= MAX_ITEM_CHARS).cloned();
        let items = items.iter().enumerate().map(|(i, item)| good(item).ok_or_else(|| format!("item {} of the list `{name}` of `{from}` is not a text of 1 to {MAX_ITEM_CHARS} characters", i + 1)));
        Ok((from.clone(), items.collect::<Result<_, _>>()?))
    }
}
