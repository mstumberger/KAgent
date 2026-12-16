//! The owner decides a finding (factory.md section 9.5): Accept makes one `self` ticket in the backlog through the normal check of part
//! 1 and starts nothing; Drop keeps it dropped; "Same as KA-n" joins it to a ticket. Only the owner's routes reach these: no tool of a
//! model has an action that decides a finding.

use serde::Serialize;

use super::findings::{Finding, State};
use super::{Review, ReviewError};
use crate::tickets::kind::SELF_PROJECT;
use crate::tickets::resolve::{resolve, Resolved};
use crate::tickets::{By, Create, Kind, Link, LinkKind, Ticket, TicketError, Update};

pub const LABEL: &str = "from-review";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Accepted {
    pub finding: Finding,
    pub ticket: Ticket,
}

fn from_ticket(e: TicketError) -> ReviewError {
    match e {
        TicketError::NotFound(m) => ReviewError::NotFound(m),
        TicketError::Failed(m) => ReviewError::Failed(m),
        TicketError::NotReady { text, .. } => ReviewError::NotReady(text),
        other => ReviewError::Invalid(other.message().to_string()),
    }
}

/// What the ticket's description says: what happened and the evidence, each line a message number and its quote.
fn description(f: &Finding) -> String {
    let mut out = format!("Found by the session review in \"{}\" (session {}).\n\n{}\n\nEvidence:\n", f.session_title, f.session, f.happened);
    for e in &f.evidence {
        out.push_str(&format!("- #{}: \"{}\"\n", e.message, e.quote));
    }
    out
}

impl Review {
    /// The finding `id` while it is proposed.
    fn proposed(&self, all: &[Finding], id: &str) -> Result<usize, ReviewError> {
        let at = all.iter().position(|f| f.id == id).ok_or_else(|| ReviewError::NotFound(format!("no finding {id}")))?;
        if all[at].state != State::Proposed {
            return Err(ReviewError::Conflict(format!("finding {id} was decided already ({})", serde_json::to_value(all[at].state).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default())));
        }
        Ok(at)
    }

    fn link(f: &Finding) -> Link {
        Link { kind: LinkKind::Conversation, value: f.session.clone(), label: "reviewed session".into() }
    }

    /// Accept: one ticket, kind `self`, project KAgent, state `backlog`, label `from-review`, by the owner. Nothing is planned or run.
    pub fn accept(&self, id: &str) -> Result<Accepted, ReviewError> {
        let _guard = self.decide_lock.lock().unwrap();
        let mut all = self.files.findings();
        let at = self.proposed(&all, id)?;
        let f = all[at].clone();
        let project = match resolve(&self.tickets, SELF_PROJECT) {
            Resolved::Found(path, _) => Some(path),
            _ => None,
        };
        let create = Create {
            project,
            title: self.redact(&f.ticket.title),
            description: self.redact(&cut(&description(&f), crate::tickets::MAX_DESCRIPTION)),
            state: Some(crate::tickets::State::Backlog),
            labels: vec![LABEL.into()],
            links: vec![Self::link(&f)],
            done_when: f.ticket.done_when.iter().map(|l| self.redact(l)).collect(),
            kind: Some(Kind::SelfWork),
            ..Default::default()
        };
        let ticket = self.tickets.create(create, By::Owner).map_err(from_ticket)?;
        all[at].state = State::Accepted;
        all[at].ticket_key = Some(ticket.key.clone());
        all[at].decided_at = Some(chrono::Utc::now());
        let finding = all[at].clone();
        self.files.save_findings(all).map_err(ReviewError::Failed)?;
        Ok(Accepted { finding, ticket })
    }

    /// Drop: the finding stays in the store, so its cause is not proposed again.
    pub fn drop_finding(&self, id: &str) -> Result<Finding, ReviewError> {
        let _guard = self.decide_lock.lock().unwrap();
        let mut all = self.files.findings();
        let at = self.proposed(&all, id)?;
        all[at].state = State::Dropped;
        all[at].decided_at = Some(chrono::Utc::now());
        let f = all[at].clone();
        self.files.save_findings(all).map_err(ReviewError::Failed)?;
        Ok(f)
    }

    /// "Same as KA-n": the finding is joined to that ticket, which gets a note by the owner and a link to the session.
    pub fn join(&self, id: &str, key: &str) -> Result<Finding, ReviewError> {
        let _guard = self.decide_lock.lock().unwrap();
        let mut all = self.files.findings();
        let at = self.proposed(&all, id)?;
        let t = self.tickets.get(key).map_err(from_ticket)?;
        let f = all[at].clone();
        let mut links = t.links.clone();
        if !links.iter().any(|l| l.kind == LinkKind::Conversation && l.value == f.session) {
            links.push(Self::link(&f));
        }
        let note = self.redact(&cut(&format!("The session review found this again in \"{}\": {}.", f.session_title, f.title), crate::tickets::MAX_NOTE));
        self.tickets.update(key, Update { note: Some(note), links: Some(links), ..Default::default() }, By::Owner).map_err(from_ticket)?;
        all[at].state = State::Joined;
        all[at].ticket_key = Some(t.key.clone());
        all[at].decided_at = Some(chrono::Utc::now());
        let f = all[at].clone();
        self.files.save_findings(all).map_err(ReviewError::Failed)?;
        Ok(f)
    }
}

fn cut(text: &str, n: usize) -> String {
    kagent_core::agent::children::cut(text, n).to_string()
}
