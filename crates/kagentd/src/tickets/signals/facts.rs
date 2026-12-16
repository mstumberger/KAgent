//! The facts of section 15, as pure functions of tickets and the clock (the desk's view and the file system are passed in).

use std::path::{Component, Path};
use std::time::Instant;

use chrono::{DateTime, Duration, Utc};

use super::{open, Proposal, ProposalKind, Signal, SignalKind, MAX_PATHS, MAX_PER_TICKET, MAX_PROPOSALS, REOPENED_DAYS, STALE_DAYS};
use crate::tickets::{Priority, State, Ticket};

fn id(t: &Ticket, kind: SignalKind, at: DateTime<Utc>) -> String {
    format!("{}:{}:{}", t.key, kind.word(), at.timestamp_micros())
}

fn signal(t: &Ticket, kind: SignalKind, at: DateTime<Utc>, what: String) -> Signal {
    Signal { id: id(t, kind, at), key: t.key.clone(), kind, what, at, new: false }
}

/// A signal whose id is made from `id_at`, not from `at` (the files: one signal of a ticket until the ticket itself changes).
fn signal_id_at(t: &Ticket, kind: SignalKind, id_at: DateTime<Utc>, at: DateTime<Utc>, what: String) -> Signal {
    Signal { id: id(t, kind, id_at), key: t.key.clone(), kind, what, at, new: false }
}

/// The path names in a ticket's title and `doneWhen` that can name a file of the project: relative, with a dot in the last part, no
/// `..`, no scheme, at most `MAX_PATHS`. Words around them mean nothing.
pub fn paths_in(t: &Ticket) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for text in std::iter::once(&t.title).chain(t.done_when.iter()) {
        for word in text.split_whitespace() {
            let w = word.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '(' | ')' | ',' | ';' | ':' | '[' | ']' | '<' | '>'));
            let w = w.trim_end_matches('.');
            let p = Path::new(w);
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let dotted = name.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()));
            let relative = !w.is_empty() && !p.is_absolute() && !w.contains("://") && p.components().all(|c| matches!(c, Component::Normal(_)));
            if w.contains('/') && dotted && relative && !out.iter().any(|x| x == w) && w.len() <= 300 {
                out.push(w.to_string());
                if out.len() == MAX_PATHS {
                    return out;
                }
            }
        }
    }
    out
}

/// The files of `paths` inside `project` that changed after `since`: regular files, reached without a link on the way (every part of
/// the path is looked at under the project's folder, one by one, so nothing outside it is ever looked at). Names, the newest time, and
/// whether every path was looked at before `deadline`. The deadline is asked before every look, inside a path too.
pub fn changed_files(project: &Path, paths: &[String], since: DateTime<Utc>, deadline: Instant) -> Option<(Vec<String>, DateTime<Utc>, bool)> {
    changed_files_until(project, paths, since, &mut || Instant::now() >= deadline)
}

/// `changed_files` with the clock as a question: `expired()` is asked before each look at the disk.
pub(super) fn changed_files_until(project: &Path, paths: &[String], since: DateTime<Utc>, expired: &mut dyn FnMut() -> bool) -> Option<(Vec<String>, DateTime<Utc>, bool)> {
    if expired() {
        return None;
    }
    let root = project.canonicalize().ok()?;
    let mut names = Vec::new();
    let mut newest: Option<DateTime<Utc>> = None;
    for p in paths {
        let mut cur = root.clone();
        let mut ok = true;
        for part in Path::new(p).components() {
            if expired() {
                return newest.map(|n| (names, n, false));
            }
            let Component::Normal(name) = part else { ok = false; break };
            cur.push(name);
            match std::fs::symlink_metadata(&cur) {
                Ok(m) if !m.file_type().is_symlink() => {}
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        // The last part was looked at above without following a link: its metadata is the file's.
        let Ok(meta) = std::fs::symlink_metadata(&cur) else { continue };
        if !meta.is_file() {
            continue;
        }
        let Ok(mtime) = meta.modified() else { continue };
        let at: DateTime<Utc> = mtime.into();
        if at > since {
            names.push(p.clone());
            newest = Some(newest.map_or(at, |n| n.max(at)));
        }
    }
    newest.map(|n| (names, n, true))
}

/// The signals of one ticket. `plan_stale` is the desk's fact for it.
pub fn of_ticket(t: &Ticket, now: DateTime<Utc>, plan_stale: bool) -> Vec<Signal> {
    let mut out = Vec::new();
    if matches!(t.state, State::InProgress | State::InReview) && now - t.updated_at >= Duration::days(STALE_DAYS) {
        out.push(signal(t, SignalKind::Stale, t.updated_at, format!("no change for {} days", (now - t.updated_at).num_days())));
    }
    // The last move of the state: out of done or dropped into an open state, lately.
    if let Some(e) = t.history.iter().rev().find(|e| e.what.starts_with("state: ")) {
        let from = e.what.strip_prefix("state: ").and_then(|r| r.split(" -> ").next()).unwrap_or("");
        if matches!(from, "done" | "dropped") && open(t) && now - e.at <= Duration::days(REOPENED_DAYS) {
            out.push(signal(t, SignalKind::Reopened, e.at, format!("reopened from {from}")));
        }
    }
    if plan_stale {
        out.push(signal(t, SignalKind::Plan, t.updated_at, "the plan no longer fits the ticket".into()));
    }
    out.truncate(MAX_PER_TICKET);
    out
}

/// The signal of the files a ticket names (needs the project's folder; the Inbox has none), and whether it was looked at in full.
pub fn of_files(t: &Ticket, deadline: Instant) -> (Option<Signal>, bool) {
    if !matches!(t.state, State::Todo | State::InProgress | State::InReview) {
        return (None, true);
    }
    let Some(project) = t.project.as_deref() else { return (None, true) };
    let paths = paths_in(t);
    if paths.is_empty() {
        return (None, true);
    }
    let Some((names, newest, complete)) = changed_files(Path::new(project), &paths, t.updated_at, deadline) else {
        return (None, Instant::now() < deadline);
    };
    let shown: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
    let more = if names.len() > 3 { format!(" and {} more", names.len() - 3) } else { String::new() };
    // One signal per ticket until the ticket itself changes: its id is made from the ticket's time, not from the file's.
    (Some(signal_id_at(t, SignalKind::Files, t.updated_at, newest, format!("{}{more} changed after this ticket", shown.join(", ")))), complete)
}

fn rank(p: Priority) -> u8 {
    match p {
        Priority::None => 0,
        Priority::Low => 1,
        Priority::Medium => 2,
        Priority::High => 3,
        Priority::Urgent => 4,
    }
}

/// A ticket that blocks an open ticket of a higher priority is proposed that priority (the highest of what it blocks).
pub fn priorities(tickets: &[Ticket]) -> Vec<Proposal> {
    let mut out = Vec::new();
    for t in tickets.iter().filter(|t| open(t)) {
        let wanted = t
            .links
            .iter()
            .filter(|l| l.kind == crate::tickets::LinkKind::Blocks)
            .filter_map(|l| tickets.iter().find(|b| b.key == l.value && b.project == t.project && open(b)))
            .map(|b| (b.priority, b.key.as_str()))
            .max_by_key(|(p, _)| rank(*p));
        let Some((to, blocked)) = wanted else { continue };
        if rank(to) > rank(t.priority) {
            out.push(Proposal {
                id: format!("{}:priority:{}:{}", t.key, t.priority.word(), to.word()),
                key: t.key.clone(),
                kind: ProposalKind::Priority,
                what: format!("{} blocks {blocked}, which is {}: raise {} from {} to {}", t.key, to.word(), t.key, t.priority.word(), to.word()),
                from: Some(t.priority.word().into()),
                to: Some(to.word().into()),
            });
            if out.len() == MAX_PROPOSALS {
                break;
            }
        }
    }
    out
}
