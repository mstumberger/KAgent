//! Which alerts a call of `ack_alerts` names, and the words of its card. The model gives ids or a filter; the daemon selects from the
//! stored alerts, so no text of the model reaches the counts or the titles.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::super::{AlertManager, AlertStatus, Severity};
use super::store::Shown;
use crate::net::guard::clean::line;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Args {
    #[serde(default)]
    pub ids: Option<Vec<String>>,
    #[serde(default)]
    pub all: Option<bool>,
    #[serde(default)]
    pub severity: Option<Severity>,
    #[serde(default)]
    pub rule: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// Any tool may be given it (tools.md section 0); the agent reads it.
    #[serde(default)]
    timeout_ms: Option<Value>,
}

impl Args {
    /// The input checked: ids or a filter, never both, never nothing. Empty strings and lists count as not given.
    pub fn read(input: &Value) -> Result<Self, String> {
        let mut a: Args = serde_json::from_value(input.clone()).map_err(|e| format!("the input is not valid: {}", line(&e.to_string(), 200)))?;
        let given = |s: Option<String>, max: usize| s.map(|t| line(&t, max)).filter(|t| !t.is_empty());
        a.rule = given(a.rule, 80);
        a.text = given(a.text, 200);
        a.note = given(a.note, 300);
        a.timeout_ms = None;
        a.ids = a.ids.filter(|l| !l.is_empty());
        if let Some(ids) = &mut a.ids {
            let mut seen = std::collections::HashSet::new();
            ids.retain(|id| seen.insert(id.clone()));
        }
        let filter = a.all == Some(true) || a.severity.is_some() || a.rule.is_some() || a.text.is_some();
        match (a.ids.is_some(), filter) {
            (true, true) => Err("give `ids` or a filter (all, severity, rule, text), not both".into()),
            (false, false) => Err("say which alerts: `ids`, `all`: true, or a `severity`, `rule` or `text`".into()),
            _ => Ok(a),
        }
    }
}

/// What a call selects now: the open alerts it names, and the ids it names that are not open alerts, with the reason.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selection {
    pub alerts: Vec<Shown>,
    pub missing: Vec<(String, String)>,
}

pub fn select(store: &AlertManager, args: &Args) -> Selection {
    let mut out = Selection::default();
    if let Some(ids) = &args.ids {
        for id in ids {
            match store.get(id) {
                Some(a) if a.status == AlertStatus::Open => out.alerts.push(Shown::of(&a)),
                Some(_) => out.missing.push((id.clone(), "it is not open any more".into())),
                None => out.missing.push((line(id, 60), "there is no alert with this id".into())),
            }
        }
        return out;
    }
    let text = args.text.as_ref().map(|t| t.to_lowercase());
    out.alerts = store.list(true, usize::MAX).iter().map(Shown::of).filter(|s| {
        args.severity.is_none_or(|v| v == s.severity)
            && args.rule.as_ref().is_none_or(|r| r.eq_ignore_ascii_case(&s.rule))
            && text.as_ref().is_none_or(|t| s.title.to_lowercase().contains(t) || s.rule.to_lowercase().contains(t))
    }).collect();
    out
}

fn word(s: Severity) -> &'static str {
    match s {
        Severity::High => "high",
        Severity::Review => "review",
        Severity::Info => "info",
    }
}

const ORDER: [Severity; 3] = [Severity::High, Severity::Review, Severity::Info];

pub fn count(n: usize) -> String {
    format!("{n} alert{}", if n == 1 { "" } else { "s" })
}

/// `acknowledge 29 alerts: 2 high, 27 review`: short enough to be said out loud.
pub fn summary(alerts: &[Shown]) -> String {
    if alerts.is_empty() {
        return "acknowledge alerts: no open alert matches".into();
    }
    let by: Vec<String> = ORDER.iter().filter_map(|s| match alerts.iter().filter(|a| a.severity == *s).count() {
        0 => None,
        n => Some(format!("{n} {}", word(*s))),
    }).collect();
    format!("acknowledge {}: {}", count(alerts.len()), by.join(", "))
}

/// One line per severity: `high: 2 persist-unit`.
pub fn by_rule(alerts: &[Shown]) -> String {
    let mut lines = Vec::new();
    for s in ORDER {
        let mut rules: BTreeMap<&str, usize> = BTreeMap::new();
        for a in alerts.iter().filter(|a| a.severity == s) {
            *rules.entry(&a.rule).or_default() += 1;
        }
        if !rules.is_empty() {
            lines.push(format!("{}: {}", word(s), rules.iter().map(|(r, n)| format!("{n} {r}")).collect::<Vec<_>>().join(", ")));
        }
    }
    lines.join("\n")
}

/// The card's text (rule 4): the counts, then every alert by title, high severity first, then the others that always ask.
pub fn card(sel: &Selection, note: Option<&str>) -> String {
    let mut out = format!("{} will be marked as acknowledged. They stay in the list; nothing is deleted.\n\n{}\n", count(sel.alerts.len()), by_rule(&sel.alerts));
    let parts: [(&str, fn(&Shown) -> bool); 3] = [
        ("High severity", |a| a.severity == Severity::High),
        ("Could be an intruder's work: look before you allow", |a| a.severity != Severity::High && a.asks),
        ("Others", |a| a.severity != Severity::High && !a.asks),
    ];
    for (head, belongs) in parts {
        let rows: Vec<String> = sel.alerts.iter().filter(|a| belongs(a)).map(|a| format!("- [{}] \"{}\" x{} ({})", a.rule, a.title, a.count, a.id)).collect();
        if !rows.is_empty() {
            out.push_str(&format!("\n{head} ({}):\n{}\n", rows.len(), rows.join("\n")));
        }
    }
    if !sel.missing.is_empty() {
        out.push_str(&format!("\nNot included:\n{}\n", reasons(&sel.missing)));
    }
    if let Some(note) = note {
        out.push_str(&format!("\nNote KAgent adds: \"{note}\"\n"));
    }
    out.push_str("\nThe quoted titles are text of logs, files and other programs.");
    out
}

pub fn reasons(left: &[(String, String)]) -> String {
    left.iter().map(|(id, why)| format!("- {id}: {why}")).collect::<Vec<_>>().join("\n")
}
