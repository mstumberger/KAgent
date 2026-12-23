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

/// The notice: keys and fixed words. Of a ticket of a project that has a rule only its key and the kind of signal are said (no file name,
/// no count): the words of a signal can carry the names of files of that project (routes.md section 12.11).
fn notice_text(new: &[(&Signal, bool)]) -> String {
    let mut parts: Vec<String> = new
        .iter()
        .take(5)
        .map(|(s, open)| if *open { format!("{}: {}", s.key, s.what) } else { format!("{}: needs a look ({})", s.key, s.kind.word()) })
        .collect();
    if new.len() > 5 {
        parts.push(format!("and {} more", new.len() - 5));
    }
    format!("Tickets that went off: {}", parts.join("; "))
}

impl Tickets {
    /// Whether text of this project's tickets may be shown outside the owner's window (a notice): the project has no rule but `any`,
    /// or it has no project (routes.md section 12.11). No rules attached: no.
    fn project_open(&self, project: Option<&str>) -> bool {
        self.rules().is_some_and(|r| r.may_receive(None, project))
    }

    /// The signals and proposals at `now`, the files looked at for at most `FILE_BUDGET`.
    pub fn signals(&self, now: DateTime<Utc>) -> Answer {
        self.signals_within(now, super::FILE_BUDGET)
    }

    /// The signals and proposals at `now`. A signal the window was not told yet is `new` and is written down; one notice names them.
    pub fn signals_within(&self, now: DateTime<Utc>, budget: std::time::Duration) -> Answer {
        let deadline = std::time::Instant::now() + budget;
        let desk = self.desk();
        let all: Vec<Ticket> = self.list(&Filter::default()).tickets;
        let tickets: Vec<Ticket> = all.iter().filter(|t| open(t)).take(MAX_TICKETS).cloned().collect();
        let mut open_project: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        let mut cut = false;
        let mut signals: Vec<Signal> = Vec::new();
        // One look at the files at a time: a look that hangs on a folder that does not answer (a dead mount) keeps its thread, and every
        // later answer goes without looking (`truncated`) instead of leaving one more thread behind it.
        let look = super::Look::take(&self.files_look);
        cut |= look.is_none();
        for t in &tickets {
            let plan_stale = works(t) && desk.as_ref().and_then(|d| d.view(&t.key).ok()).is_some_and(|v| v.phase == Phase::Planned && v.stale);
            signals.extend(facts::of_ticket(t, now, plan_stale));
            let shown = *open_project.entry(t.key.clone()).or_insert_with(|| self.project_open(t.project.as_deref()));
            // The rule comes before the look: the files of a project with a rule are not even looked at.
            if shown && look.is_some() {
                let (found, complete) = facts::of_files(t, deadline);
                cut |= !complete;
                signals.extend(found);
            }
        }
        drop(look);
        // The workers' signals (section 15.1): a snapshot of the daemon's own record, the rules pure, no lock held.
        let open_keys: std::collections::HashSet<&str> = tickets.iter().map(|t| t.key.as_str()).collect();
        let mut snaps = self.workers.get().map(|w| w.snapshots(now)).unwrap_or_default();
        snaps.retain(|s| open_keys.contains(s.key.as_str()));
        let worker_signals = super::worker::of_workers(&snaps, now);
        signals.sort_by(|a, b| b.at.cmp(&a.at).then(a.id.cmp(&b.id)));
        let truncated = cut || signals.len() > MAX_SIGNALS;
        signals.truncate(MAX_SIGNALS);

        let mut proposals = facts::priorities(&all);
        if let Some(d) = &desk {
            proposals.extend(tickets.iter().filter_map(|t| plan_proposal(d, t)));
        }
        let _guard = self.lock.lock().unwrap();
        let Ok(mut record) = self.record() else {
            // A record that cannot be read: nothing is said as new (it could not be written down, so it would be said again at every
            // look), nothing is refused, and the page says so.
            proposals.truncate(MAX_PROPOSALS);
            return Answer { signals, proposals, worker_signals, truncated, record_broken: true };
        };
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
                let new: Vec<(&Signal, bool)> = signals.iter().filter(|s| s.new).map(|s| (s, open_project.get(&s.key).copied().unwrap_or(false))).collect();
                let _ = self.events.send(AgentEvent::notice("info", notice_text(&new)));
            } else {
                // Not written down: not said, so the next look says it again rather than never.
                signals.iter_mut().for_each(|s| s.new = false);
            }
        }
        Answer { signals, proposals, worker_signals, truncated, record_broken: false }
    }
}
