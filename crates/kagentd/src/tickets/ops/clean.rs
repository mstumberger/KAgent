//! The input checks of ticket changes: what a title, labels, links or a parent may hold (moved from ops.rs).

use chrono::Utc;

use super::*;

pub(super) fn chars(s: &str) -> usize {
    s.chars().count()
}

pub(super) fn clean_title(t: &str) -> Result<String, TicketError> {
    let t = t.trim();
    if t.is_empty() || chars(t) > MAX_TITLE {
        return Err(invalid(format!("title: 1 to {MAX_TITLE} characters (it has {})", chars(t))));
    }
    if t.contains('\n') {
        return Err(invalid("title: one line"));
    }
    Ok(t.to_string())
}

pub(super) fn clean_description(d: &str) -> Result<String, TicketError> {
    if chars(d) > MAX_DESCRIPTION {
        return Err(invalid(format!("description: at most {MAX_DESCRIPTION} characters (it has {}); keep the details in a linked file or in notes", chars(d))));
    }
    Ok(d.to_string())
}

pub(super) fn clean_labels(labels: &[String]) -> Result<Vec<String>, TicketError> {
    let mut out: Vec<String> = Vec::new();
    for l in labels {
        let l = l.trim();
        if l.is_empty() || chars(l) > MAX_LABEL || l.contains(',') {
            return Err(invalid(format!("labels: 1 to {MAX_LABEL} characters each, no comma (got {l:?})")));
        }
        if !out.iter().any(|x| x == l) {
            out.push(l.to_string());
        }
    }
    if out.len() > MAX_LABELS {
        return Err(invalid(format!("labels: at most {MAX_LABELS} (got {})", out.len())));
    }
    Ok(out)
}

pub(super) fn clean_done_when(lines: &[String]) -> Result<Vec<String>, TicketError> {
    let out: Vec<String> = lines.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    if out.len() > MAX_DONE_WHEN {
        return Err(invalid(format!("doneWhen: at most {MAX_DONE_WHEN} lines (got {})", out.len())));
    }
    if let Some(l) = out.iter().find(|l| chars(l) > MAX_DONE_WHEN_LINE) {
        return Err(invalid(format!("doneWhen: a line is at most {MAX_DONE_WHEN_LINE} characters ({:?}...)", head(l))));
    }
    Ok(out)
}

fn head(s: &str) -> String {
    s.chars().take(30).collect()
}

pub(super) fn clean_links(links: &[Link]) -> Result<Vec<Link>, TicketError> {
    if links.len() > MAX_LINKS {
        return Err(invalid(format!("links: at most {MAX_LINKS} (got {})", links.len())));
    }
    let mut out = Vec::new();
    for l in links {
        let value = l.value.trim().to_string();
        if value.is_empty() || chars(&value) > MAX_LINK_VALUE {
            return Err(invalid(format!("links: a value is 1 to {MAX_LINK_VALUE} characters")));
        }
        let ok = match l.kind {
            LinkKind::Conversation => value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            LinkKind::Commit => (7..=40).contains(&value.len()) && value.chars().all(|c| c.is_ascii_hexdigit()),
            LinkKind::Range => crate::gitref::check_range(&value).is_ok(),
            LinkKind::Url => value.starts_with("http://") || value.starts_with("https://"),
            LinkKind::Blocks => number_of(&value).is_some(),
        };
        if !ok {
            let want = match l.kind {
                LinkKind::Conversation => "a session id".to_string(),
                LinkKind::Commit => "a commit id of 7 to 40 hex characters".into(),
                LinkKind::Range => crate::gitref::check_range(&value).err().map_or("a git range".into(), |e| format!("a git range ({e})")),
                LinkKind::Url => "an http or https URL".into(),
                LinkKind::Blocks => "a ticket key like KA-12".into(),
            };
            return Err(invalid(format!("links: {value:?} is not {want}")));
        }
        let link = Link { kind: l.kind, value, label: l.label.trim().chars().take(100).collect() };
        if !out.contains(&link) {
            out.push(link);
        }
    }
    Ok(out)
}

pub(super) fn clean_assignee(a: Option<&str>) -> Result<Option<String>, TicketError> {
    match a.map(str::trim).filter(|a| !a.is_empty()) {
        None => Ok(None),
        Some("owner") => Ok(Some("owner".into())),
        Some(other) => Err(invalid(format!("assignee: the owner or nobody (got {other:?}); a worker comes with the workflow runs"))),
    }
}

/// A parent must be a ticket of the same project and must not make a cycle.
pub(super) fn check_parent(file: &ProjectFile, own_key: Option<&str>, parent: &str) -> Result<(), TicketError> {
    if own_key == Some(parent) {
        return Err(invalid("parent: a ticket cannot be its own parent"));
    }
    if !file.tickets.iter().any(|t| t.key == parent) {
        return Err(invalid(format!("parent: no ticket {parent} in this project")));
    }
    let mut at = Some(parent.to_string());
    let mut steps = 0;
    while let Some(k) = at {
        if own_key == Some(k.as_str()) {
            return Err(invalid(format!("parent: {parent} is below this ticket: that would make a cycle")));
        }
        at = file.tickets.iter().find(|t| t.key == k).and_then(|t| t.parent.clone());
        steps += 1;
        if steps > MAX_TICKETS {
            break;
        }
    }
    Ok(())
}

/// A `blocks` link names another ticket of the same project (tickets.md section 12).
pub(super) fn check_blocks(file: &ProjectFile, own_key: Option<&str>, links: &[Link]) -> Result<(), TicketError> {
    for l in links.iter().filter(|l| l.kind == LinkKind::Blocks) {
        if own_key == Some(l.value.as_str()) {
            return Err(invalid("links: a ticket cannot block itself"));
        }
        if !file.tickets.iter().any(|t| t.key == l.value) {
            return Err(invalid(format!("links: no ticket {} in this project to block", l.value)));
        }
    }
    Ok(())
}

/// The owner's answers as notes `by: owner`, each within the note's limits.
pub(super) fn answer_notes(answers: &[String], have: usize) -> Result<Vec<Note>, TicketError> {
    if have + answers.len() > MAX_NOTES {
        return Err(TicketError::Limit(format!("a ticket holds at most {MAX_NOTES} notes")));
    }
    answers
        .iter()
        .map(|a| {
            if chars(a) > MAX_NOTE {
                return Err(invalid(format!("an answer is at most {MAX_NOTE} characters (it has {})", chars(a))));
            }
            Ok(Note { at: Utc::now(), by: By::Owner, text: a.clone() })
        })
        .collect()
}

pub(super) fn entry(by: By, what: impl Into<String>) -> Entry {
    Entry { at: Utc::now(), by, what: what.into() }
}

pub(in crate::tickets) fn cap_history(t: &mut Ticket) {
    if t.history.len() > MAX_HISTORY {
        let extra = t.history.len() - MAX_HISTORY;
        t.history.drain(..extra);
    }
}

pub(super) fn number_of(key: &str) -> Option<(&str, u64)> {
    let (prefix, n) = key.rsplit_once('-')?;
    Some((prefix, n.parse().ok()?))
}
