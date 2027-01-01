//! `tickets {action: add | update | list | close, ...}` (tickets.md section 5): the agent's way to the project's list.
//! `list` is read-only; the other actions change a ticket and ask like a mutating tool, and always out loud from voice.
//! Results are worded per `agent-loop.md` section B.

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use kagent_core::tool::{CallAssessment, OutcomeLookup, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use serde::Deserialize;
use serde_json::{json, Value};

use super::store::project_name;
use super::{By, Filter, Kind, Priority, State, Ticket, TicketError, Tickets, Update};

pub type TicketsCell = Arc<OnceLock<Arc<Tickets>>>;

/// Lines `list` writes before it says how many more there are.
const LIST_LINES: usize = 30;

pub const DESCRIPTION: &str = "The owner's list of tickets for the project of this conversation (or the Inbox when it has none): add, update, list, close. Use it when the owner says 'add to the todo: ...', 'add a ticket', 'remind me to ...' or 'what is on my list' and no multi-step job is running; todo_write is only the working list of a multi-step job you are doing now. Actions: add {title, kind?, project?, description?, state?, priority?, labels?, done_when?, parent?, answers?}; update {key, title?, description?, state?, priority?, labels?, done_when?, parent?, note?, answers?}; list {state?, label?, text?, all_projects?}; close {key, note?} marks it done; out_of_line {key?} reads the marks that say a linked ticket changed (only the owner resolves them). review starts the session review of today's sessions when the owner asks for it ('review today's sessions'); its findings are decided by the owner only, in the window. plan_todo plans the ready self tickets now when the owner says 'work on your todo' (Claude Code plans, nothing is built; the owner reads each plan and says go in the window). A ticket that is not a note must be ready: a project (by name) and done_when; if it is not, nothing is stored and the result lists what is missing and carries the ask_owner card for the first item: show that card, then add again with his answers (the card's answers are his words). Never send ready or context: the store computes the first and the daemon attaches the second. State is backlog, todo, in_progress, in_review, done or dropped; priority none, low, medium, high or urgent.";

pub struct TicketsTool {
    contract: ToolContract,
    cell: TicketsCell,
    /// What a turn may receive of another project (routes.md section 12.11); the daemon always attaches it.
    pub(super) rules: Option<Arc<kagent_core::content_rule::ContentRules>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Input {
    pub action: String,
    pub key: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub state: Option<State>,
    pub priority: Option<Priority>,
    pub labels: Option<Vec<String>>,
    pub done_when: Option<Vec<String>>,
    pub parent: Option<String>,
    pub note: Option<String>,
    pub text: Option<String>,
    pub label: Option<String>,
    pub all_projects: bool,
    /// Not accepted (refused with a clear result): computed or attached by the store and the daemon.
    pub ready: Option<Value>,
    pub context: Option<Value>,
    pub kind: Option<Kind>,
    pub project: Option<String>,
    pub answers: Option<Vec<String>>,
}

impl TicketsTool {
    pub fn new(cell: TicketsCell) -> Self {
        let contract = ToolContract::read_only(
            "tickets",
            DESCRIPTION,
            json!({"type":"object","required":["action"],"properties":{
                "action":{"type":"string","enum":["add","update","list","close","out_of_line","review","plan_todo"]},
                "key":{"type":"string","description":"The ticket key, like KA-12 (update, close)."},
                "title":{"type":"string"},
                "description":{"type":"string","description":"Markdown."},
                "state":{"type":"string","enum":["backlog","todo","in_progress","in_review","done","dropped"]},
                "priority":{"type":"string","enum":["none","low","medium","high","urgent"]},
                "labels":{"type":"array","items":{"type":"string"}},
                "done_when":{"type":"array","items":{"type":"string"},"description":"Lines that say when the ticket is done."},
                "parent":{"type":"string","description":"The key of the parent ticket in the same project."},
                "note":{"type":"string"},
                "text":{"type":"string","description":"list: text in the key, title or description."},
                "label":{"type":"string","description":"list: one label."},
                "all_projects":{"type":"boolean","description":"list: every project, not only this conversation's."},
                "kind":{"type":"string","enum":["note","project","machine","self"],"description":"add: note (a reminder, needs only a title), project (code or docs in a project: needs project and done_when), machine (this computer: needs done_when), self (KAgent itself: project KAgent and done_when). Left out: note."},
                "project":{"type":"string","description":"add: the NAME of a project of the owner (not a path)."},
                "answers":{"type":"array","items":{"type":"string"},"description":"add, update: the owner's own words that answered your questions, exactly as he said them; kept as his notes."}
            }}),
        )
        .mutating(SideEffect::Workspace, Risk::Low);
        Self { contract, cell, rules: None }
    }

    /// Under the project rules: `list` with all projects leaves out the tickets of a project whose rule refuses the turn's models.
    pub fn with_rules(mut self, rules: Arc<kagent_core::content_rule::ContentRules>) -> Self {
        self.rules = Some(rules);
        self
    }
}

pub(super) fn input_of(value: Value) -> Result<Input, String> {
    kagent_core::tools::parse::<Input>(value).map_err(|e| format!("the input is not valid: {e}"))
}

fn unknown_key(key: &str) -> ToolOutput {
    ToolOutput::not_done(&format!("no ticket {key}"), "call tickets list to see the keys")
}

pub(super) fn refusal(e: TicketError, what: &str) -> ToolOutput {
    match e {
        TicketError::NotReady { text, .. } => ToolOutput::not_done(&format!("{what}: {text}"), "ask the owner, then call again"),
        TicketError::NotFound(m) => ToolOutput::not_done(&m, "call tickets list to see the keys"),
        TicketError::Invalid(m) | TicketError::Limit(m) => ToolOutput::not_done(&format!("{what}: {m}"), "fix that and call again"),
        TicketError::Failed(m) => ToolOutput::error(m),
    }
}

fn line(t: &Ticket) -> String {
    let labels = if t.labels.is_empty() { String::new() } else { format!(" ({})", t.labels.join(", ")) };
    let marks = if t.out_of_line.is_empty() { String::new() } else { format!(" [out of line: {}]", t.out_of_line.len()) };
    format!("{} [{}, {}] {}{labels}{marks}", t.key, t.state.word(), t.priority.word(), t.title)
}

/// The answer of `list` for these tickets.
pub fn list_text(tickets: &[Ticket], scope: &str) -> String {
    if tickets.is_empty() {
        return format!("No tickets in {scope}.");
    }
    let mut out: Vec<String> = tickets.iter().take(LIST_LINES).map(line).collect();
    if tickets.len() > LIST_LINES {
        out.push(format!("({} more: narrow it with state, label or text)", tickets.len() - LIST_LINES));
    }
    format!("{} in {scope}:\n{}", if tickets.len() == 1 { "1 ticket".to_string() } else { format!("{} tickets", tickets.len()) }, out.join("\n"))
}

impl TicketsTool {
    pub(super) async fn project(&self, hub: &Tickets, session: &str) -> Option<String> {
        hub.conversation()?.project(session).await
    }

    async fn update(&self, hub: &Tickets, project: Option<&str>, i: Input, close: bool, ctx: &ToolContext) -> ToolOutput {
        let Some(key) = i.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) else {
            return ToolOutput::not_done("this action needs a key", "pass key (call tickets list to see them)");
        };
        // Only the calling project's tickets: another project's key is not found from here.
        match hub.get(key) {
            Ok(t) if t.project.as_deref() != project => return unknown_key(key),
            Err(_) => return unknown_key(key),
            Ok(t) if close && t.state == State::Done => return ToolOutput::not_done(&format!("{key} is already done"), "nothing to do"),
            Ok(_) => {}
        }
        if i.project.is_some() || i.kind.is_some() {
            return ToolOutput::not_done("the project and the kind of a ticket cannot be changed here", "make a new ticket in the other project, or leave the owner to change it");
        }
        let answers = match self.gather(hub, ctx, project, project, i.answers.as_deref().unwrap_or(&[]), false).await {
            Ok(g) => g.answers,
            Err(o) => return o,
        };
        let update = Update {
            answers,
            title: i.title,
            description: i.description,
            state: if close { Some(State::Done) } else { i.state },
            priority: i.priority,
            labels: i.labels,
            done_when: i.done_when,
            parent: i.parent.map(|p| Some(p).filter(|p| !p.is_empty())),
            note: i.note,
            ..Default::default()
        };
        match hub.update(key, update, By::Agent) {
            Ok((_, said)) if said.is_empty() => ToolOutput::not_done(&format!("nothing to change on {key}"), "pass a field to change"),
            Ok((_, said)) if close => ToolOutput::ok(format!("{key} is done.{}", if said.iter().any(|s| s == "note added") { " Note added." } else { "" })),
            Ok((_, said)) => ToolOutput::ok(format!("{key} updated: {}.", said.join("; "))),
            Err(e) => refusal(e, &format!("{key} was not changed")),
        }
    }

    /// The marks of one ticket or of the calling project (tickets.md section 12): read-only; resolving is the owner's.
    fn out_of_line(&self, hub: &Tickets, project: Option<String>, i: Input) -> ToolOutput {
        let scope = project_name(project.as_deref());
        let filter = Filter { project: Some(project.clone().unwrap_or_else(|| "inbox".into())), ..Default::default() };
        let mut tickets = hub.list(&filter).tickets;
        if let Some(key) = i.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            tickets.retain(|t| t.key == key);
            if tickets.is_empty() {
                return unknown_key(key);
            }
        }
        let lines: Vec<String> = tickets
            .iter()
            .filter(|t| !t.out_of_line.is_empty())
            .map(|t| {
                let marks: Vec<String> = t.out_of_line.iter().map(|m| format!("{} {} ({})", m.source, m.what, m.at.format("%Y-%m-%d %H:%M"))).collect();
                format!("{} is out of line: {}", t.key, marks.join("; "))
            })
            .collect();
        if lines.is_empty() {
            return ToolOutput::ok(format!("Nothing is out of line in {scope}."));
        }
        ToolOutput::ok(lines.into_iter().take(LIST_LINES).collect::<Vec<_>>().join("\n"))
    }

    fn list(&self, hub: &Tickets, project: Option<String>, i: Input, session: &str) -> ToolOutput {
        let scope = if i.all_projects { "all projects".to_string() } else { project_name(project.as_deref()) };
        let filter = Filter {
            project: if i.all_projects { None } else { Some(project.unwrap_or_else(|| "inbox".into())) },
            state: i.state,
            label: i.label.filter(|l| !l.trim().is_empty()),
            text: i.text.filter(|l| !l.trim().is_empty()),
        };
        let mut tickets = hub.list(&filter).tickets;
        // Another project's tickets only where its rule allows this turn's models; nothing is said about the rest (routes.md 12.11).
        if let Some(rules) = &self.rules {
            let turn = rules.scope_for_call(session);
            tickets.retain(|t| rules.may_receive(turn.as_ref(), t.project.as_deref()));
        }
        ToolOutput::ok(list_text(&tickets, &scope))
    }
}

#[async_trait]
impl Tool for TicketsTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let i = input_of(input.clone()).unwrap_or_default();
        let what = match i.action.as_str() {
            "add" => format!("add the ticket \"{}\"", i.title.as_deref().unwrap_or("")),
            "update" => format!("change ticket {}", i.key.as_deref().unwrap_or("?")),
            "close" => format!("close ticket {}", i.key.as_deref().unwrap_or("?")),
            "review" => "start the session review of today's sessions (Claude Code reads them on your subscription)".to_string(),
            "plan_todo" => "plan the ready self tickets now (Claude Code plans each on your subscription; nothing is built)".to_string(),
            _ => "list the tickets".to_string(),
        };
        let a = CallAssessment::from_contract(&self.contract, what, format!("tickets {}", i.action));
        match i.action.as_str() {
            // `go` changes nothing from here (it is refused at execution), so no card is shown for it.
            "list" | "out_of_line" | "go" => a.as_read_only(),
            // Asked out loud from voice in every mode (permission.rs `voice_asks`), like the calendar changes.
            _ => CallAssessment { always_ask: true, ..a },
        }
    }

    /// An `add` whose answer was lost is looked up by its title before it is made again (agent-loop.md B.4).
    fn outcome(&self, input: &Value) -> Option<OutcomeLookup> {
        let i = input_of(input.clone()).ok().filter(|i| i.action == "add")?;
        let title = i.title.as_deref().unwrap_or_default().trim().to_string();
        let shown = kagent_core::util::truncate_str(&title, 80).to_string();
        let kind = i.kind.map(|k| format!("{k:?}")).unwrap_or_default();
        Some(OutcomeLookup { what: format!("the ticket \"{shown}\""), lookup: format!("tickets with action list and text \"{shown}\""), tools: vec!["tickets:list".into()], identity: format!("{}\n{kind}\n{title}", i.project.as_deref().unwrap_or_default().trim()) })
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Some(hub) = self.cell.get() else { return Ok(ToolOutput::error("the tickets module is not running")) };
        let i = match input_of(input) {
            Ok(i) => i,
            Err(e) => return Ok(ToolOutput::error(e)),
        };
        if i.ready.is_some() || i.context.is_some() {
            return Ok(ToolOutput::not_done("ready is computed by the store and context is attached by the daemon from the conversation: neither can be set", "remove ready and context and call again"));
        }
        if let Some(refused) = super::tool_left_out::refusal(hub, &i) {
            return Ok(refused);
        }
        let project = self.project(hub, &ctx.session_id).await;
        Ok(match i.action.as_str() {
            "add" => self.add(hub, project, i, &ctx).await,
            "update" => self.update(hub, project.as_deref(), i, false, &ctx).await,
            "close" => self.update(hub, project.as_deref(), i, true, &ctx).await,
            "list" => self.list(hub, project, i, &ctx.session_id),
            "out_of_line" => self.out_of_line(hub, project, i),
            // The go is the owner's (factory.md section 5.6): not declared, and refused here by the desk itself.
            "go" => go_refused(hub, i.key.as_deref()).await,
            // The owner's word starts a review (factory.md section 9.6); a finding is decided only by the owner, on the page.
            "review" => review_start(hub).await,
            // "Work on your todo" (factory.md section 10.5): plans of the ready self tickets, one at a time; never a build.
            "plan_todo" => plan_todo(hub),
            // `accept`, `drop`, `join` of a finding are not actions of a model (factory.md section 9.5).
            other => ToolOutput::not_done(&format!("unknown action {other:?}"), "use add, update, list or close, out_of_line to read the marks (only the owner resolves them), review to start the session review (only the owner decides a finding, on the Tickets view's Review), or plan_todo to plan the ready self tickets"),
        })
    }
}

/// The session review of today's sessions, started by the owner's word (the call asked him first).
async fn review_start(hub: &Tickets) -> ToolOutput {
    let Some(review) = hub.review() else { return ToolOutput::error("the session review is not running in this process") };
    match review.start(None, false).await {
        Ok(n) => ToolOutput::ok(format!("The session review of {n} sessions started: the findings are on the Tickets view's Review.")),
        Err(e) => ToolOutput::not_done(&format!("the session review did not start: {}", e.message()), "tell the owner why"),
    }
}

/// The owner's "work on your todo" (the call asked him first): the ready self tickets are planned in the daemon, one at a time.
fn plan_todo(hub: &Tickets) -> ToolOutput {
    let Some(q) = hub.self_queue() else { return ToolOutput::error("the self queue is not running in this process") };
    match q.plan_now() {
        Ok(keys) if keys.is_empty() => ToolOutput::ok("No self ticket waits for a plan: nothing was started."),
        Ok(keys) => ToolOutput::ok(format!("Planning {} self tickets one at a time: {}. One message tells you when the plans are ready; nothing is built.", keys.len(), keys.join(", "))),
        Err(e) => ToolOutput::not_done(&format!("the plans did not start: {e}"), "tell the owner why"),
    }
}

/// A model's (or a worker's) `go`: the desk refuses every caller but the owner, so nothing starts.
async fn go_refused(hub: &Tickets, key: Option<&str>) -> ToolOutput {
    let why = match (hub.desk(), key) {
        (Some(desk), Some(key)) => desk.go(key, "", super::desk::go::Caller::Model).await.err().map(|e| e.message().to_string()).unwrap_or_default(),
        _ => super::desk::go::ONLY_OWNER.to_string(),
    };
    ToolOutput::not_done(&why, "tell the owner the plan is on the ticket: he reads it and clicks Go in the window")
}
