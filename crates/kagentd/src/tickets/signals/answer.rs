//! `GET /api/tickets/signals`: the signals and the proposals now, from facts. Read-only except the record of what was said once.

use chrono::{DateTime, Utc};
use kagent_core::protocol::AgentEvent;

use super::facts;
use super::record::remember;
use super::settings::OnChange;
use super::{open, Answer, Proposal, ProposalKind, Signal, MAX_PROPOSALS, MAX_SIGNALS, MAX_TICKETS};
use crate::tickets::desk::{Desk, Phase, AUTO_OFF};
use crate::tickets::{Filter, Kind, State, Ticket, Tickets};

fn works(t: &Ticket) -> bool {
    matches!(t.kind, Some(Kind::Project | Kind::SelfWork))
}

/// The proposal to plan again, or to plan at all because the desk waits for the click (`propose` mode only).
fn plan_proposal(desk: &Desk, t: &Ticket) -> Option<Proposal> {
    if !works(t) || !t.ready || !matches!(t.state, State::Todo | State::InProgress | State::InReview) {
        return None;
    }
    if desk.issues().mode(t.project.as_deref()) == OnChange::Off {
        return None;
    }
    let v = desk.view(&t.key).ok()?;
    let what = match v.phase {
        Phase::Planned if v.stale => format!("{} changed after its plan: plan it again?", t.key),
        Phase::Waiting if v.reason == AUTO_OFF => format!("{} waits for your click to be planned: plan it?", t.key),
        _ => return None,
    };
    Some(Proposal { id: format!("{}:plan:{}", t.key, Desk::brief_hash(t)), key: t.key.clone(), kind: ProposalKind::Plan, what, from: None, to: None })
}

fn notice_text(new: &[&Signal]) -> String {
    let mut parts: Vec<String> = new.iter().take(5).map(|s| format!("{}: {}", s.key, s.what)).collect();
    if new.len() > 5 {
        parts.push(format!("and {} more", new.len() - 5));
    }
    format!("Tickets that went off: {}", parts.join("; "))
}

impl Tickets {
    /// The signals and proposals at `now`. A signal the window was not told yet is `new` and is written down; one notice names them.
    pub fn signals(&self, now: DateTime<Utc>) -> Answer {
        let desk = self.desk();
        let all: Vec<Ticket> = self.list(&Filter::default()).tickets;
        let tickets: Vec<Ticket> = all.iter().filter(|t| open(t)).take(MAX_TICKETS).cloned().collect();
        let mut signals: Vec<Signal> = Vec::new();
        for t in &tickets {
            let plan_stale = works(t) && desk.as_ref().and_then(|d| d.view(&t.key).ok()).is_some_and(|v| v.phase == Phase::Planned && v.stale);
            signals.extend(facts::of_ticket(t, now, plan_stale));
            signals.extend(facts::of_files(t));
        }
        signals.sort_by(|a, b| b.at.cmp(&a.at).then(a.id.cmp(&b.id)));
        let truncated = signals.len() > MAX_SIGNALS;
        signals.truncate(MAX_SIGNALS);

        let mut proposals = facts::priorities(&all);
        if let Some(d) = &desk {
            proposals.extend(tickets.iter().filter_map(|t| plan_proposal(d, t)));
        }
        let _guard = self.lock.lock().unwrap();
        let mut record = self.record();
        proposals.retain(|p| !record.refused.contains(&p.id));
        proposals.truncate(MAX_PROPOSALS);
        let mut told = false;
        for s in &mut signals {
            if !record.said.contains(&s.id) {
                s.new = true;
                told = true;
                remember(&mut record.said, &s.id);
            }
        }
        if told {
            if self.save_record(&record).is_ok() {
                let new: Vec<&Signal> = signals.iter().filter(|s| s.new).collect();
                let _ = self.events.send(AgentEvent::notice("info", notice_text(&new)));
            } else {
                // Not written down: not said, so the next look says it again rather than never.
                signals.iter_mut().for_each(|s| s.new = false);
            }
        }
        Answer { signals, proposals, truncated }
    }
}
