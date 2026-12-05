//! Aligning on change (tickets.md section 12, I6): a change to a ticket marks the open tickets linked to it "out of line", and
//! only the owner resolves a mark. Nothing here changes a linked ticket's state, text or links.

use chrono::Utc;
use serde::Deserialize;

use super::store::ProjectFile;
use super::*;

/// What the owner does with a mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Accept,
    Dismiss,
}

/// The body of `POST /api/tickets/:key/align`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AlignInput {
    pub mark: String,
    pub action: Action,
}

fn blocked(t: &Ticket) -> Vec<&str> {
    t.links.iter().filter(|l| l.kind == LinkKind::Blocks).map(|l| l.value.as_str()).collect()
}

fn open(t: &Ticket) -> bool {
    !matches!(t.state, State::Done | State::Dropped)
}

/// Put `mark` on `target`, replacing the earlier mark of the same source and kind; at most `MAX_MARKS`, the oldest goes first.
fn put(target: &mut Ticket, mark: Mark) {
    target.out_of_line.retain(|m| m.id != mark.id);
    target.out_of_line.push(mark);
    if target.out_of_line.len() > MAX_MARKS {
        let extra = target.out_of_line.len() - MAX_MARKS;
        target.out_of_line.drain(..extra);
    }
}

/// Mark what is linked to `new` after it changed from `old`; the keys of the tickets that got a mark.
pub(super) fn mark_changes(file: &mut ProjectFile, old: &Ticket, new: &Ticket) -> Vec<String> {
    let key = new.key.clone();
    let mut scope: Vec<&str> = Vec::new();
    if old.title != new.title {
        scope.push("title");
    }
    if old.description != new.description {
        scope.push("description");
    }
    if old.done_when != new.done_when {
        scope.push("doneWhen");
    }
    let mut wanted: Vec<(String, MarkKind, String)> = Vec::new();
    let linked: Vec<String> = file
        .tickets
        .iter()
        .filter(|t| t.parent.as_deref() == Some(key.as_str()))
        .map(|t| t.key.clone())
        .chain(blocked(new).into_iter().map(str::to_string))
        .collect();
    for target in &linked {
        if old.state != new.state {
            wanted.push((target.clone(), MarkKind::State, format!("state: {} -> {}", old.state.word(), new.state.word())));
        }
        if !scope.is_empty() {
            wanted.push((target.clone(), MarkKind::Scope, format!("{} changed", scope.join(", "))));
        }
    }
    let (before, after) = (blocked(old), blocked(new));
    for t in after.iter().filter(|t| !before.contains(t)) {
        wanted.push((t.to_string(), MarkKind::Blocking, format!("{key} now blocks this ticket")));
    }
    for t in before.iter().filter(|t| !after.contains(t)) {
        wanted.push((t.to_string(), MarkKind::Blocking, format!("{key} no longer blocks this ticket")));
    }
    let mut marked = Vec::new();
    for (target, kind, what) in wanted {
        let Some(t) = file.tickets.iter_mut().find(|t| t.key == target && t.key != key && open(t)) else { continue };
        put(t, Mark { id: format!("{key}:{}", kind.word()), source: key.clone(), kind, what, at: Utc::now() });
        if !marked.contains(&target) {
            marked.push(target);
        }
    }
    marked
}

impl Tickets {
    /// The owner's answer to one mark (the only way a mark goes). `accept` writes a note that quotes the change; `dismiss` just
    /// removes it; both leave a history line. Never changes the ticket's state, text or links.
    pub fn align(&self, key: &str, input: &AlignInput) -> Result<Ticket, TicketError> {
        let _guard = self.lock.lock().unwrap();
        let mut file = self.locate(key)?;
        let idx = file.tickets.iter().position(|t| t.key == key).expect("located");
        let mut t = file.tickets[idx].clone();
        let Some(at) = t.out_of_line.iter().position(|m| m.id == input.mark) else {
            return Err(TicketError::NotFound(format!("{key} has no mark {}", input.mark)));
        };
        let mark = t.out_of_line.remove(at);
        let now = Utc::now();
        let by = By::Owner;
        let what = format!("{} ({})", mark.source, mark.what);
        match input.action {
            Action::Accept => {
                let source = file.tickets.iter().find(|s| s.key == mark.source);
                let now_is = source.map_or(format!("{} no longer exists", mark.source), |s| format!("{} is now: {}, \"{}\"", s.key, s.state.word(), s.title));
                let text = format!("Aligned with {}: {}. {}.", mark.source, mark.what, now_is);
                if t.notes.len() >= MAX_NOTES {
                    return Err(TicketError::Limit(format!("{key} has {MAX_NOTES} notes, the most one ticket holds: delete none, dismiss this mark instead")));
                }
                t.notes.push(Note { at: now, by, text: text.chars().take(MAX_NOTE).collect() });
                t.history.push(Entry { at: now, by, what: format!("aligned with {what}: accepted") });
            }
            Action::Dismiss => t.history.push(Entry { at: now, by, what: format!("aligned with {what}: dismissed") }),
        }
        t.updated_at = now;
        super::ops::cap_history(&mut t);
        file.tickets[idx] = t.clone();
        self.save(&file)?;
        self.announce(key, t.project.as_deref(), false);
        Ok(t)
    }
}
