//! The switching question (time-tracker.md section 6): when the evidence points at another ticket for longer than a set time, ask once.
//! A pure state machine over a clock the caller passes; it sends nothing and stores nothing.

use super::settings::SwitchSection;

/// What the latest work sample says: the ticket, the project (as a decision names it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub ticket: String,
    pub project: String,
    /// When the evidence first pointed at this ticket in this project, without a break.
    pub since: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: String,
    pub ticket: String,
    pub project: String,
    /// The evidence began then: a decision covers the time from here.
    pub since: i64,
    pub asked_at: i64,
    pub text: String,
}

/// The answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Switch,
    Stay,
    NotWork,
}

impl Answer {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "switch" => Some(Self::Switch),
            "stay" => Some(Self::Stay),
            "notwork" => Some(Self::NotWork),
            _ => None,
        }
    }
}

/// A question that gets no answer is let go after this long: no answer is no change.
pub const OPEN_SECS: i64 = 600;

#[derive(Debug, Default)]
pub struct Asker {
    pub pending: Option<Question>,
    last_asked: Option<i64>,
    seen: Option<Evidence>,
    next_id: u64,
}

impl Asker {
    /// A tick. `latest` is `(ticket, project)` of the latest work sample that has a project (the ticket its evidence points at, if any), `None`
    /// when this sample says nothing (a browser, time outside work): the evidence is then neither confirmed nor lost. Work in another project
    /// with no evidence ends the old one. `blocked`: a call is detected. `decided(project, ticket, since)`: the
    /// owner already answered for this evidence.
    pub fn observe(&mut self, now: i64, latest: Option<(Option<String>, String)>, current: Option<&str>, cfg: &SwitchSection, blocked: bool, decided: &dyn Fn(&str, &str, i64) -> bool) -> Option<Question> {
        if self.pending.as_ref().is_some_and(|q| now - q.asked_at >= OPEN_SECS) {
            self.pending = None;
        }
        match latest {
            Some((Some(ticket), project)) => match &self.seen {
                Some(s) if s.ticket == ticket && s.project == project => {}
                _ => self.seen = Some(Evidence { ticket, project, since: now }),
            },
            Some((None, project)) if self.seen.as_ref().is_some_and(|s| s.project != project) => self.seen = None,
            _ => {}
        }
        let seen = self.seen.as_ref()?;
        if !cfg.ask || blocked || self.pending.is_some() || current == Some(seen.ticket.as_str()) {
            return None;
        }
        if now - seen.since < i64::from(cfg.after_min) * 60 || self.last_asked.is_some_and(|t| now - t < i64::from(cfg.every_min) * 60) {
            return None;
        }
        if decided(&seen.project, &seen.ticket, seen.since) {
            return None;
        }
        self.next_id += 1;
        let text = if current.is_some() { format!("You seem to be on {} now. Switch the timer?", seen.ticket) } else { format!("You seem to be on {} now. Start the timer on it?", seen.ticket) };
        let q = Question { id: format!("q{}-{now}", self.next_id), ticket: seen.ticket.clone(), project: seen.project.clone(), since: seen.since, asked_at: now, text };
        self.last_asked = Some(now);
        self.pending = Some(q.clone());
        Some(q)
    }

    /// The owner answered: the open question, if `id` is its.
    pub fn take(&mut self, id: &str) -> Option<Question> {
        if self.pending.as_ref().is_some_and(|q| q.id == id) {
            self.pending.take()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests;
