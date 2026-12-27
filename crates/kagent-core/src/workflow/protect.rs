//! Protected paths of a run (workflows.md section 31, security work): the owner's patterns on the implementer step and on the run. No
//! worker may change what they cover. The engine's side is `protect_run.rs`, the snapshot `protect_walk.rs`, the tool level
//! `agent::children::write_guard`. There is a way to add a protection and none to take one away.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::definition::{Definition, Role, Step};
use super::writeset;

/// Patterns on a definition's step, and in one request of the owner.
pub const MAX_STEP: usize = 50;
/// Patterns on a run.
pub const MAX_RUN: usize = 100;

/// One protected pattern of a run and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Protected {
    pub pattern: String,
    pub by: By,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Definition,
    Owner,
}

/// The patterns alone.
pub fn patterns(protected: &[Protected]) -> Vec<String> {
    protected.iter().map(|p| p.pattern.clone()).collect()
}

/// A pattern as it is kept and compared: `docs/` is `docs`.
fn plain(pattern: &str) -> &str {
    pattern.trim().trim_end_matches('/')
}

/// `more` added to `to`; one that is there already is not added twice.
pub fn add(to: &mut Vec<Protected>, more: &[String], by: By, at: DateTime<Utc>) {
    for p in more {
        if !to.iter().any(|o| plain(&o.pattern) == plain(p)) {
            to.push(Protected { pattern: plain(p).to_string(), by, at });
        }
    }
}

/// The protections of a run that starts: those a re-run carries, and the definition's.
pub fn at_start(def: &Definition, carried: Vec<Protected>, now: DateTime<Utc>) -> Vec<Protected> {
    let mut out = carried;
    if let Some(step) = def.step(Role::Implementer) {
        add(&mut out, &step.protect, By::Definition, now);
    }
    out
}

/// What is wrong with a list of patterns, naming the entry (`protect[1]: ...`), or `None`.
pub fn list_problem(list: &[String]) -> Option<String> {
    if list.len() > MAX_STEP {
        return Some(format!("protect: 1 to {MAX_STEP} patterns, not {}", list.len()));
    }
    let problem = |p: &str| p.chars().any(char::is_control).then(|| "no control characters".to_string()).or_else(|| writeset::pattern_problem(p));
    list.iter().enumerate().find_map(|(i, p)| problem(p).map(|why| format!("protect[{i}]: {why}")))
}

/// What is wrong with the `protect` of a step, or `None`.
pub fn step_problem(step: &Step) -> Option<String> {
    if step.protect.is_empty() {
        return None;
    }
    if step.role != Role::Implementer {
        return Some("protect: only the implementer step has `protect`".into());
    }
    list_problem(&step.protect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_is_added_once_and_keeps_where_it_came_from() {
        let mut list = Vec::new();
        add(&mut list, &["docs/".into(), ".env".into()], By::Definition, Utc::now());
        add(&mut list, &["docs".into(), "src".into()], By::Owner, Utc::now());
        assert_eq!(list.iter().map(|p| (p.pattern.as_str(), p.by)).collect::<Vec<_>>(), [("docs", By::Definition), (".env", By::Definition), ("src", By::Owner)]);
    }

    #[test]
    fn a_bad_pattern_is_named_and_an_unknown_field_is_refused() {
        for bad in ["/etc/x", "~/x", "../x", "a//b", "[ab]", ".git/hooks", ".kagent", "", "a**", "a\nb"] {
            let why = list_problem(&["ok".into(), bad.to_string()]).unwrap_or_default();
            assert!(why.starts_with("protect[1]: "), "{bad}: {why}");
        }
        assert!(list_problem(&vec!["a".to_string(); MAX_STEP + 1]).unwrap().contains("1 to 50"));
        assert_eq!(list_problem(&["scripts/gate.sh".into(), "tests/fixtures/**".into(), ".env".into()]), None);
        assert!(serde_json::from_str::<Protected>(r#"{"pattern":"a","by":"owner","at":"2030-01-01T00:00:00Z","off":true}"#).is_err());
    }
}
