//! What the `tickets` tool does not do for a conversation that leaves out a tool (context.md section 10): the desk and the self queue
//! start coding agents in sessions of their own, which nothing would hold to the conversation's list.

use kagent_core::agent::left_out::of_caller;
use kagent_core::tool::ToolOutput;

use super::kind::Kind;
use super::tool::Input;
use super::{State, Tickets};

/// The refusal of a call that starts a coding agent, or leaves a ticket behind that is planned without the owner's click.
pub(super) fn refusal(hub: &Tickets, i: &Input) -> Option<ToolOutput> {
    let starts = match i.action.as_str() {
        "review" | "plan_todo" => true,
        // Planned at once (factory.md section 5.1), unless it waits in the backlog for the Plan button; the self queue plans from there too.
        "add" => match super::tool_add::kind_of(i) {
            Kind::Note => false,
            Kind::SelfWork => true,
            _ => i.state != Some(State::Backlog),
        },
        "update" => i.key.as_deref().and_then(|key| hub.get(key.trim()).ok()).is_some_and(|t| t.kind == Some(Kind::SelfWork)),
        _ => false,
    };
    (starts && of_caller().hides_any_tool()).then(|| {
        let next = if i.action == "add" { "add it with state backlog, where it waits for the owner's Plan click (not a self ticket), or tell the owner" } else { "tell the owner: he does it in the window" };
        ToolOutput::not_done("this conversation leaves out tools, and this would start a coding agent that is not held to that", next)
    })
}
