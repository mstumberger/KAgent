//! The answer of the check script cut into its rows (security-checks.md section 18.1 V3 and V4). A line counts as a marker only when it
//! holds the run's token and names the row that is due.

use std::collections::HashMap;

use super::server_script::ROWS;

pub const ROW_MAX: usize = 200 * 1024;
/// The status of a row whose program or file the server does not have.
pub const NOT_THERE: i32 = 78;
/// The status of a searching row that could not open every folder: what it printed is true, and it is not all.
pub const PARTIAL: i32 = 65;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub status: i32,
    /// Untrusted: what the server printed.
    pub text: String,
}

/// What one row gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said<'a> {
    Text(&'a str),
    NotThere,
    /// Missing, cut, too long or ended with a failure: never read as clean.
    NotChecked,
}

#[derive(Debug, Default)]
pub struct Rows(HashMap<&'static str, Row>);

impl Rows {
    /// The exit status of a row that ran to its end line.
    pub fn status(&self, id: &str) -> Option<i32> {
        self.0.get(id).map(|r| r.status)
    }

    pub fn not_there(&self, id: &str) -> bool {
        self.said(id) == Said::NotThere
    }

    /// The text of a row that searched only part of what it is asked to.
    pub fn partial(&self, id: &str) -> Option<&str> {
        self.0.get(id).filter(|r| r.status == PARTIAL).map(|r| r.text.as_str())
    }

    pub fn said(&self, id: &str) -> Said<'_> {
        match self.0.get(id) {
            Some(Row { status: 0, text }) => Said::Text(text),
            Some(Row { status: NOT_THERE, .. }) => Said::NotThere,
            _ => Said::NotChecked,
        }
    }
}

/// Only a row with both of its markers is kept.
pub fn parse(answer: &str, token: &str) -> Rows {
    let marker = format!("@{token} ");
    let mut rows = Rows::default();
    // The row that is open: its name, its text and whether it grew past the cap.
    let mut open: Option<(&'static str, String, bool)> = None;
    for line in answer.split('\n') {
        let mark = line.strip_prefix(&marker);
        match (mark, &mut open) {
            (Some(rest), None) => {
                let id = rest.strip_prefix("b ").and_then(|b| ROWS.iter().map(|r| r.0).find(|id| *id == b));
                // A row is taken once.
                open = id.filter(|id| !rows.0.contains_key(id)).map(|id| (id, String::new(), false));
            }
            (Some(rest), Some((id, _, _))) if rest.strip_prefix("e ").and_then(|r| r.strip_prefix(*id)).is_some_and(|r| r.starts_with(' ')) => {
                let status = rest.rsplit(' ').next().and_then(|s| s.parse::<i32>().ok());
                if let (Some(status), Some((id, text, long))) = (status, open.take()) {
                    if !long {
                        rows.0.insert(id, Row { status, text: text.trim_end_matches('\n').to_string() });
                    }
                }
            }
            (_, Some((_, text, long))) => {
                if text.len() + line.len() >= ROW_MAX {
                    *long = true;
                } else {
                    text.push_str(line);
                    text.push('\n');
                }
            }
            _ => {}
        }
    }
    rows
}
