//! What the rules of one server check make of the rows (security-checks.md section 18): findings, counts for the note, and what was not
//! checked. A row that did not answer is never clean: what was found in it before is kept, and the owner gets the command to run.

use super::checks::{Found, NewAsset, Outcome, Report, Unread};
use super::server_rows::{Rows, Said};
use crate::net::guard::clean;

/// The kind of the asset a server finding names: the part of the server it is about.
pub const PART: &str = "part";
/// The start of a piece of a run's note that "Not checked" repeats.
pub const NOT_CHECKED: &str = "not checked";
const UNANSWERED: &str = "the server did not answer the reads of this check";

/// What one rule found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub part: &'static str,
    pub severity: &'static str,
    pub title: &'static str,
    /// Tells two findings of one part apart; it holds nothing that changes from run to run.
    pub key: String,
    pub place: String,
    pub caveat: &'static str,
    pub fix: &'static str,
}

#[derive(Debug, Default)]
pub struct Judged {
    pub hits: Vec<Hit>,
    /// Counts and fixed words only: it is stored with the run.
    pub counts: Vec<String>,
    missing: Vec<String>,
    unread: Vec<&'static str>,
    answered: bool,
}

impl Judged {
    /// The text of a row. A row the server does not have answers as `None` too, and counts as answered.
    pub fn read<'a>(&mut self, rows: &'a Rows, row: &str, part: &'static str, what: &str, command: &str) -> Option<&'a str> {
        match rows.said(row) {
            Said::Text(text) => {
                self.answered = true;
                Some(text)
            }
            Said::NotThere => {
                self.answered = true;
                None
            }
            Said::NotChecked => {
                let why = match rows.ended(row) {
                    true if row == "docker" => "docker is not running",
                    true => "needs root",
                    false => "no answer",
                };
                self.not_checked(part, what, why, command);
                None
            }
        }
    }

    pub fn not_checked(&mut self, part: &'static str, what: &str, why: &str, command: &str) {
        self.unread.push(part);
        let line = format!("{NOT_CHECKED} ({why}): {what}, run `{command}` on the server");
        if !self.missing.contains(&line) {
            self.missing.push(line);
        }
    }

    pub fn answer(&mut self) {
        self.answered = true;
    }

    pub fn report(self, alias: &str) -> Report {
        let mut report = Report::ended(if self.answered { Outcome::Ran } else { Outcome::Failed(UNANSWERED.into()) });
        let note: Vec<String> = self.counts.into_iter().chain(self.missing).collect();
        report.note = (!note.is_empty()).then(|| note.join("; "));
        report.assets.push(NewAsset { kind: "server", value: alias.to_string(), raw: None, parent: None, in_scope: true });
        let mut parts: Vec<&str> = self.hits.iter().map(|h| h.part).collect();
        parts.sort_unstable();
        parts.dedup();
        report.assets.extend(parts.into_iter().map(|p| NewAsset { kind: PART, value: p.to_string(), raw: None, parent: Some(("server", alias.to_string())), in_scope: true }));
        report.unread = self.unread.into_iter().map(|p| Unread::Asset(PART, p.as_bytes().to_vec())).collect();
        report.found = self.hits.into_iter().map(found).collect();
        report
    }
}

/// The finding of a hit: `raw` is the part, then the key (`findings.rs` takes the asset from what stands before the NUL).
fn found(h: Hit) -> Found {
    let place = clean::line(&h.place, 200);
    let mut raw = h.part.as_bytes().to_vec();
    raw.push(0);
    raw.extend_from_slice(h.key.as_bytes());
    Found { severity: h.severity, title: h.title, evidence: place.clone(), place, raw, caveat: h.caveat, fix: h.fix, asset: PART }
}

/// The first word of a name a server gave, if it is a plain one: no argument, no assignment, nothing hidden.
pub fn word(raw: &str, extra: &str) -> Option<String> {
    let first = raw.split_whitespace().next()?;
    let plain = first.len() <= 80 && first.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    plain.then(|| first.to_string())
}
