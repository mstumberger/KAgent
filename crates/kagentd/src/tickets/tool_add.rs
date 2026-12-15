//! `tickets add` (factory.md section 3): the kind, the project by name, the refusal with one question per missing item.

use kagent_core::tool::{ToolContext, ToolOutput};

use super::kind::{Kind, Missing, SELF_PROJECT};
use super::resolve::{self, Resolved};
use super::store::project_name;
use super::tool::{refusal, Input, TicketsTool};
use super::{By, Create, Tickets, TicketError};

/// The kind a call means: the one it names, else `project` when it names a project or done-when lines (work cannot hide as a note by
/// leaving the kind out), else `note`.
pub(super) fn kind_of(i: &Input) -> Kind {
    i.kind.unwrap_or(if i.project.as_deref().is_some_and(|p| !p.trim().is_empty()) || i.done_when.as_ref().is_some_and(|d| d.iter().any(|l| !l.trim().is_empty())) { Kind::Project } else { Kind::Note })
}

impl TicketsTool {
    pub(super) async fn add(&self, hub: &Tickets, session_project: Option<String>, i: Input, ctx: &ToolContext) -> ToolOutput {
        let Some(title) = i.title.clone().filter(|t| !t.trim().is_empty()) else {
            return ToolOutput::not_done("add needs a title", "pass title");
        };
        let kind = kind_of(&i);
        let asked = i.project.as_deref().map(str::trim).filter(|p| !p.is_empty());
        let resolved = asked.map(|a| resolve::resolve(hub, a));
        let mut project: Option<String> = None;
        let mut named: Option<String> = None;
        match &resolved {
            Some(Resolved::Found(path, name)) => {
                project = Some(path.clone());
                named = Some(name.clone());
            }
            Some(_) => {}
            // No name: the folder of the conversation (a note, a project or a self ticket); a machine ticket belongs to no project.
            None if kind != Kind::Machine => {
                project = session_project.clone();
                named = session_project.as_deref().and_then(|p| hub.projects().and_then(|r| r.list().ok()).and_then(|l| l.into_iter().find(|e| e.path == p).map(|e| e.name)));
            }
            None => {}
        }
        if kind == Kind::SelfWork && project.is_some() && !named.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(SELF_PROJECT)) {
            return ToolOutput::not_done(&format!("a self ticket is for the project {SELF_PROJECT} only"), &format!("pass project {SELF_PROJECT}, or use kind project for another project"));
        }
        // A name the owner has no project for is a question, never a guess; a note with an unknown project is refused too.
        let unresolved = asked.is_some() && project.is_none();
        if unresolved && kind == Kind::Note {
            return ToolOutput::not_done("the note was not added: its project is not known", &resolve::question(hub, asked, resolved.as_ref()));
        }
        let g = match self.gather(hub, ctx, session_project.as_deref(), project.as_deref(), i.answers.as_deref().unwrap_or(&[]), true).await {
            Ok(g) => g,
            Err(o) => return o,
        };
        let create = Create {
            project: project.clone(),
            title,
            description: i.description.unwrap_or_default(),
            state: i.state,
            priority: i.priority,
            labels: i.labels.unwrap_or_default(),
            parent: i.parent,
            links: g.links,
            assignee: None,
            done_when: i.done_when.unwrap_or_default(),
            kind: Some(kind),
            context: g.context,
            answers: g.answers,
        };
        match hub.create(create, By::Agent) {
            Ok(t) => {
                let kind_word = if kind == Kind::Note { String::new() } else { format!(", {}", kind.word()) };
                let held = if g.withheld { " The conversation was not copied: its project has a rule for what leaves it." } else { "" };
                ToolOutput::ok(format!("Added {} \"{}\" ({}, {}{kind_word}) to {}.{held}", t.key, t.title, t.state.word(), t.priority.word(), named.unwrap_or_else(|| project_name(project.as_deref()))))
            }
            Err(TicketError::NotReady { missing, .. }) => not_ready(hub, &missing, asked, resolved.as_ref()),
            Err(e) => refusal(e, "the ticket was not added"),
        }
    }
}

/// One question per missing item, in the order of the list.
fn not_ready(hub: &Tickets, missing: &[Missing], asked: Option<&str>, resolved: Option<&Resolved>) -> ToolOutput {
    let lines: Vec<String> = missing
        .iter()
        .map(|m| match m {
            Missing::Project => format!("- {}", resolve::question(hub, asked, resolved)),
            Missing::DoneWhen => format!("- {}", m.question()),
        })
        .collect();
    ToolOutput::not_done(
        "the ticket was not added: it is not ready, and nothing was stored",
        &format!("ask the owner these questions, one at a time, then call add again with his answers:\n{}", lines.join("\n")),
    )
}
