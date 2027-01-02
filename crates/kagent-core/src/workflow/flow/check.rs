//! The rules of a flow (flows.md section 2.3, security work): one plain sentence that names the node or the edge, the first problem wins. They
//! run when a definition is saved, when its file is read and again when a run starts.

use super::definition::{Edge, FlowDefinition, Known, Node, Op, Place};
use super::template::{pieces, refs_of, Piece, Ref};
use super::{KEPT_NAMES, MAX_BUTTONS, MAX_BUTTON_CHARS, MAX_EDGES, MAX_EDGE_ROUNDS, MAX_NODES, MAX_PROMPT_CHARS, MAX_REFS, MAX_TEXT_CHARS, MAX_TITLE_CHARS};
use crate::workflow::checks::MAX_CHECKS;
use crate::workflow::definition::{coder_model_problem, valid_model_ref, valid_name, Do, Kind};

/// A word of the definition inside a sentence: short and on one line.
pub(super) fn shown(text: &str) -> String {
    text.chars().take(60).flat_map(char::escape_debug).collect()
}

/// A sentence of a check, on one line and not without end.
pub(super) fn shown_line(text: &str) -> String {
    text.chars().take(300).flat_map(char::escape_debug).collect()
}

pub(super) fn at(node: &Node) -> String {
    format!("node `{}`", shown(node.id()))
}

/// Why a flow does not start the workflow `name`.
pub(in crate::workflow) fn no_budget(name: &str) -> String {
    format!("neither the flow nor the workflow `{}` has a run budget (budget.run), and a run that a flow starts needs one", shown(name))
}

fn arrow(e: &Edge) -> String {
    format!("edge `{}` -> `{}`", shown(&e.from), shown(&e.to))
}

/// Why `name` is no flow's name. `taken` by a workflow is the store's question.
pub fn name_problem(name: &str) -> Option<String> {
    if !valid_name(name) {
        return Some("name: lower case letters, digits and hyphens, at most 64, starting with a letter or digit".into());
    }
    KEPT_NAMES.contains(&name).then(|| format!("name: `{name}` is kept for KAgent's own use: choose another name"))
}

impl FlowDefinition {
    pub fn check(&self, known: &Known) -> Result<(), String> {
        if let Some(why) = name_problem(&self.name) {
            return Err(why);
        }
        if self.description.trim().is_empty() || self.description.chars().count() > 300 {
            return Err("description: 1 to 300 characters".into());
        }
        self.budget.check()?;
        if self.nodes.is_empty() || self.nodes.len() > MAX_NODES {
            return Err(format!("nodes: 1 to {MAX_NODES}, not {}", self.nodes.len()));
        }
        if self.edges.len() > MAX_EDGES {
            return Err(format!("edges: at most {MAX_EDGES}, not {}", self.edges.len()));
        }
        for (i, n) in self.nodes.iter().enumerate() {
            if !valid_name(n.id()) {
                return Err(format!("{}: an id is lower case letters, digits and hyphens, at most 64", at(n)));
            }
            if self.nodes[..i].iter().any(|o| o.id() == n.id()) {
                return Err(format!("{}: the id is used twice", at(n)));
            }
        }
        for n in &self.nodes {
            check_node(n, known, self.budget.run.is_none())?;
        }
        let checks = self.nodes.iter().filter(|n| matches!(n, Node::Check { .. })).count();
        if checks > MAX_CHECKS {
            return Err(format!("a flow has at most {MAX_CHECKS} check nodes, not {checks}"));
        }
        let starts = self.nodes.iter().filter(|n| matches!(n, Node::Start { .. })).count();
        if starts != 1 {
            return Err(format!("a flow has exactly one start node, not {starts}"));
        }
        self.check_inner()?;
        self.check_edges()?;
        self.check_shape()?;
        self.nodes.iter().try_for_each(|n| self.check_items(n).and_then(|()| self.check_refs(n)))
    }

    fn check_edges(&self) -> Result<(), String> {
        for (i, e) in self.edges.iter().enumerate() {
            for id in [&e.from, &e.to] {
                if self.node(id).is_none() {
                    return Err(format!("{}: there is no node `{}`", arrow(e), shown(id)));
                }
            }
            let Some(from) = self.node(&e.from) else { continue };
            if matches!(from, Node::End { .. }) {
                return Err(format!("{}: an end has no next node", arrow(e)));
            }
            if matches!(self.node(&e.to), Some(Node::Start { .. })) {
                return Err(format!("{}: nothing leads back to the start", arrow(e)));
            }
            if !from.outcomes().contains(&e.on.as_str()) {
                return Err(format!("{}: `{}` is not an outcome of `{}` ({})", arrow(e), shown(&e.on), e.from, from.outcomes().join(", ")));
            }
            if self.edges[..i].iter().any(|o| o.from == e.from && o.on == e.on) {
                return Err(format!("node `{}`: two edges leave it on `{}`", e.from, e.on));
            }
            if let Some(n) = e.max_rounds.filter(|n| !(1..=MAX_EDGE_ROUNDS).contains(n)) {
                return Err(format!("{}: max_rounds is 1 to {MAX_EDGE_ROUNDS}, not {n}", arrow(e)));
            }
        }
        for n in self.nodes.iter().filter(|n| self.runner_of(n.id()).is_none()) {
            // A node may have no edge for `failed`: the run fails with it.
            for on in n.outcomes().into_iter().filter(|on| *on != "failed" || matches!(n, Node::WaitOwner { .. })) {
                if self.edge(n.id(), on).is_some() {
                    continue;
                }
                return Err(match n {
                    Node::Decision { .. } => format!("{}: a decision needs an edge for `yes` and one for `no`, and `{on}` is missing", at(n)),
                    Node::WaitOwner { .. } => format!("{}: the button `{on}` has no edge", at(n)),
                    _ => format!("{}: it has no edge for `{on}`", at(n)),
                });
            }
        }
        Ok(())
    }

    fn check_shape(&self) -> Result<(), String> {
        let Some(start) = self.start() else { return Ok(()) };
        let from_start = self.after(start.id());
        if let Some(n) = self.nodes.iter().find(|n| n.id() != start.id() && !from_start.contains(n.id()) && self.runner_of(n.id()).is_none()) {
            return Err(format!("{}: nothing leads to it from the start", at(n)));
        }
        let is_end = |id: &str| matches!(self.node(id), Some(Node::End { .. }));
        if let Some(n) = self.nodes.iter().find(|n| !is_end(n.id()) && self.runner_of(n.id()).is_none() && !self.after(n.id()).iter().any(|id| is_end(id))) {
            return Err(format!("{}: no end can be reached from it", at(n)));
        }
        match self.free_loop() {
            Some(path) => Err(format!("the loop {} has no edge with max_rounds", path.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(" -> "))),
            None => Ok(()),
        }
    }

    /// Every reference names a node that can have run before, and a field it has.
    fn check_refs(&self, n: &Node) -> Result<(), String> {
        // What a for_each runs stands where that stands.
        let before = self.before(self.runner_of(n.id()).unwrap_or(n).id());
        for r in refs_of(n) {
            let Some(id) = r.node() else { continue };
            let words = match &r {
                Ref::Field(id, name) => format!("nodes.{id}.fields.{name}"),
                _ => format!("nodes.{id}.text"),
            };
            let Some(target) = self.node(id) else { return Err(format!("{}: `{{{{{words}}}}}` names a node that does not exist", at(n))) };
            if !before.contains(id) {
                return Err(format!("{}: `{words}`: node `{id}` never runs before it", at(n)));
            }
            if let (Ref::Field(_, name), Some(fields)) = (&r, target.fields()) {
                if !fields.contains(&name.as_str()) {
                    return Err(format!("{}: `{words}`: node `{id}` has no field `{name}`", at(n)));
                }
            }
        }
        Ok(())
    }
}

/// `unlimited`: the flow has no run budget.
fn check_node(n: &Node, known: &Known, unlimited: bool) -> Result<(), String> {
    let at = at(n);
    if let Some((field, text)) = n.template() {
        let max = if matches!(n, Node::Workflow { .. } | Node::Worker { .. } | Node::Skill { .. } | Node::Conversation { .. }) { MAX_PROMPT_CHARS } else { MAX_TEXT_CHARS };
        if text.trim().is_empty() || text.chars().count() > max {
            return Err(format!("{at}: `{field}` is 1 to {max} characters"));
        }
        let parts = pieces(text).map_err(|what| {
            format!("{at}: `{{{{{}}}}}` is not known: a template has only {{{{input.goal}}}}, {{{{input.project}}}}, {{{{nodes.<id>.text}}}} and {{{{nodes.<id>.fields.<name>}}}}", shown(&what))
        })?;
        if parts.iter().filter(|p| matches!(p, Piece::Ref(_))).count() > MAX_REFS {
            return Err(format!("{at}: at most {MAX_REFS} references in one text"));
        }
    }
    match n {
        Node::Workflow { workflow, .. } => {
            let def = (known.workflow)(workflow).map_err(|why| format!("{at}: {why}"))?;
            if def.doing(Do::Push).is_some() || def.doing(Do::PullRequest).is_some() {
                return Err(format!("{at}: the workflow `{}` has a push or a pull request step, which a flow does not run", shown(workflow)));
            }
            if unlimited && def.budget.run.is_none() {
                return Err(format!("{at}: {}", no_budget(workflow)));
            }
        }
        Node::Worker { worker, model, .. } | Node::Skill { worker, model, .. } => {
            if !(known.profile)(worker.kind, &worker.profile) {
                let what = if worker.kind == Kind::Coder { "coding agent" } else { "subagent" };
                return Err(format!("{at}: there is no {what} profile `{}`", shown(&worker.profile)));
            }
            match (worker.kind, model) {
                (Kind::Coder, Some(m)) => coder_model_problem(m).map_or(Ok(()), |why| Err(format!("{at}: {why}")))?,
                (Kind::Subagent, Some(m)) if !valid_model_ref(m) => return Err(format!("{at}: '{}' is not a model ref (<providerId>::<modelId>)", shown(m))),
                _ => {}
            }
            if let Some(skill) = n.skill().filter(|s| !(known.skill)(s)) {
                return Err(format!("{at}: there is no skill `{}`", shown(skill)));
            }
        }
        Node::Tool { tool, args, .. } => {
            if let Some(why) = (known.tool)(tool, args) {
                return Err(format!("{at}: {why}"));
            }
        }
        Node::Check { .. } => {
            let Some(c) = n.command() else { return Ok(()) };
            // Said first: a reference in a command is the mistake to explain, whatever else is wrong with the words.
            if c.argv.iter().chain(&c.cwd).chain(&c.env).any(|w| w.contains("{{")) {
                return Err(format!("{at}: a command never holds `{{{{`: text of another node is not put into a command"));
            }
            c.check(&at)?;
        }
        Node::Decision { field, op, value, .. } => {
            if Ref::parse(field).is_none() {
                return Err(format!("{at}: `field` is one reference like nodes.<id>.fields.<name>, not `{}`", shown(field)));
            }
            let chars = value.text().chars().count();
            if chars == 0 || chars > MAX_TEXT_CHARS {
                return Err(format!("{at}: `value` is 1 to {MAX_TEXT_CHARS} characters"));
            }
            if matches!(op, Op::Lt | Op::Gt) && value.number().is_none() {
                return Err(format!("{at}: `{}` needs a number in `value`", op.word()));
            }
        }
        Node::WaitOwner { buttons, .. } => {
            if buttons.is_empty() || buttons.len() > MAX_BUTTONS {
                return Err(format!("{at}: 1 to {MAX_BUTTONS} buttons, not {}", buttons.len()));
            }
            let bad = |b: &String| b.trim().is_empty() || b.trim() != b || b.chars().count() > MAX_BUTTON_CHARS || b.chars().any(char::is_control);
            if buttons.iter().any(bad) || buttons.iter().enumerate().any(|(i, b)| buttons[..i].contains(b)) {
                return Err(format!("{at}: a button is 1 to {MAX_BUTTON_CHARS} characters, and each one once"));
            }
        }
        Node::Start { by, .. } => {
            if by.is_empty() || by.iter().enumerate().any(|(i, b)| by[..i].contains(b)) {
                return Err(format!("{at}: `by` is one or more of hand, schedule, trigger, each once"));
            }
        }
        Node::Conversation { to, title, .. } => {
            let good = |t: &String| !t.trim().is_empty() && t.chars().count() <= MAX_TITLE_CHARS && !t.contains("{{") && !t.chars().any(char::is_control);
            match (to, title) {
                (Place::New, Some(t)) if good(t) => {}
                (Place::New, _) => return Err(format!("{at}: a new conversation needs a `title` of 1 to {MAX_TITLE_CHARS} characters on one line, without `{{{{`")),
                (Place::Origin, None) => {}
                (Place::Origin, Some(_)) => return Err(format!("{at}: `title` is for a new conversation only")),
            }
        }
        Node::ForEach { .. } | Node::Notify { .. } | Node::End { .. } => {}
    }
    Ok(())
}
