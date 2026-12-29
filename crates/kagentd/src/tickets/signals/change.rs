//! What an owner's edit may start (tickets.md section 15, `issues.onChange`). Only `do` acts here, and it starts one thing: the desk's
//! plan run (the desk's cap, rule and checks apply). A build starts only with the owner's Go (factory.md section 5.6).

use std::sync::Arc;

use chrono::Utc;
use kagent_core::audit::remote;
use kagent_core::protocol::AgentEvent;

use super::settings::{IssuesSection, OnChange};
use crate::tickets::desk::{Desk, Phase, Trigger};
use crate::tickets::{By, Kind, State, Ticket, Tickets, Update};

pub const DO_NOTE: &str = "Planned again because you changed it (issues.onChange: do). Nothing is built until you say go.";

impl Desk {
    /// The `issues` settings now.
    pub fn issues(&self) -> IssuesSection {
        self.settings.read().unwrap().issues_config()
    }
}

/// Called by `update` after a change was saved. Nothing happens unless the owner made it, it edited the description or `doneWhen` of a
/// ready `project` or `self` ticket that is open and not in backlog, and the project's mode is `do`.
pub(crate) fn changed(hub: &Tickets, old: &Ticket, new: &Ticket, by: By) {
    if by != By::Owner || (old.description == new.description && old.done_when == new.done_when) {
        return;
    }
    // A text from outside never plans by an edit: a kind and a line given to a captured page stay a wait for Plan (factory.md 12.3).
    if new.outside_text {
        return;
    }
    if !matches!(new.kind, Some(Kind::Project | Kind::SelfWork)) || !new.ready || !matches!(new.state, State::Todo | State::InProgress | State::InReview) {
        return;
    }
    let Some(desk) = hub.desk() else { return };
    if desk.issues().mode(new.project.as_deref()) != OnChange::Do {
        return;
    }
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
    let key = new.key.clone();
    // The plan belongs to the Paired device that changed the ticket (remote.md section 10.2).
    rt.spawn(remote::scope(remote::current(), async move { plan_again(desk, key).await }));
}

async fn plan_again(desk: Arc<Desk>, key: String) {
    let hub = desk.tickets.clone();
    let Ok(view) = desk.view(&key) else { return };
    // A ticket that is being planned or built is left alone: no second plan, and never a message to a worker.
    if matches!(view.phase, Phase::Planning | Phase::Building | Phase::Dropped) {
        tracing::info!(key = %key, "issues.onChange do: {} is {:?}, nothing starts", key, view.phase);
        return;
    }
    let at = Utc::now();
    if !hub.take_start(at) {
        tracing::info!(key = %key, "issues.onChange do: the {} plans of this hour are used, nothing starts", super::DO_PER_HOUR);
        return;
    }
    match desk.start(&key, Trigger::Click, None).await {
        Ok(_) => {
            if let Err(e) = hub.update(&key, Update { note: Some(DO_NOTE.into()), ..Default::default() }, By::Agent) {
                tracing::warn!(key = %key, "the note of issues.onChange was not written: {}", e.message());
            }
            let _ = hub.events.send(AgentEvent::notice("info", format!("{key}: planned again because you changed it. Read the plan, then Go.")));
        }
        Err(e) => {
            hub.refund_start(at);
            tracing::info!(key = %key, "issues.onChange do: the desk did not plan: {}", e.message());
        }
    }
}
