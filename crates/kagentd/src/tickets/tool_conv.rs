//! What the daemon takes from the calling conversation for a ticket (factory.md section 3.5): the link, the piece of the transcript
//! and the owner's answers. Nothing here comes from a model's input except the answers, which are checked against the stored messages.

use kagent_core::tool::{ToolContext, ToolOutput};

use super::context::{self, Context};
use super::tool::TicketsTool;
use super::{Link, LinkKind, Tickets};

#[derive(Default)]
pub(super) struct Gathered {
    pub context: Option<Context>,
    pub answers: Vec<String>,
    pub links: Vec<Link>,
    /// The conversation's project has a rule and the ticket is for another one: nothing was copied.
    pub withheld: bool,
}

impl TicketsTool {
    /// The context (when `want_context`), the checked answers and the conversation link for a ticket of `ticket_project`, from the
    /// conversation of `ctx`. An answer that is not the owner's own words, or a conversation that cannot be read, refuses the call.
    pub(super) async fn gather(&self, hub: &Tickets, ctx: &ToolContext, session_project: Option<&str>, ticket_project: Option<&str>, answers: &[String], want_context: bool) -> Result<Gathered, ToolOutput> {
        let messages = match hub.conversation() {
            Some(c) if !ctx.session_id.is_empty() => c.messages(&ctx.session_id).await,
            _ => None,
        };
        let Some(messages) = messages else {
            if answers.iter().any(|a| !a.trim().is_empty()) {
                return Err(ToolOutput::not_done("the owner's answers cannot be checked: this conversation cannot be read", "leave answers out; his words stay in the conversation"));
            }
            return Ok(Gathered::default());
        };
        let withheld = match (session_project, &self.rules) {
            (Some(sp), Some(rules)) => Some(sp) != ticket_project && !rules.may_receive(None, Some(sp)),
            _ => false,
        };
        let mut g = Gathered { withheld, ..Default::default() };
        if !messages.is_empty() {
            g.links.push(Link { kind: LinkKind::Conversation, value: ctx.session_id.clone(), label: String::new() });
        }
        let redact = ctx.services.as_ref().and_then(|s| s.redact.read().unwrap().clone());
        let redact = |t: &str| redact.as_ref().map_or_else(|| t.to_string(), |f| f(t));
        let checked = context::verify_answers(&messages, answers).map_err(|bad| {
            ToolOutput::not_done(&format!("an answer is not the owner's own words in this conversation: {bad:?}"), "pass exactly what he said, or ask him again")
        })?;
        if withheld {
            return Ok(g);
        }
        g.answers = checked.iter().map(|a| redact(a)).collect();
        if want_context {
            g.context = context::build(&messages, &redact);
        }
        Ok(g)
    }
}
