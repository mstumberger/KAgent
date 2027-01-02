//! What each entry of `<config>` and `<data>` is to a backup (backup.md section 3): ONE table. A name that is not in it is kept and named in the
//! report, so the data of a new feature is never lost silently; a test fails on a name of the code that is missing here.

/// The class of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// The owner's data, or KAgent's memory of what it did.
    Keep,
    /// A SQLite database: a clean copy goes in, never the file.
    Db,
    /// A secret, or a list of who may use KAgent: left out.
    Key,
    /// Can be downloaded again: left out and named.
    Fetch,
    /// Made again by itself, or of use only to the process that wrote it: left out.
    Drop,
}

use Class::{Db, Drop, Fetch, Keep, Key};

/// `config/...`: the first match wins; `*` stands for any text inside one name; an entry stands for everything below it.
const CONFIG: &[(Class, &[&str])] = &[
    (Key, &["token", "calendar.json", "providers.json.v2.bak", "agent-tokens.json", "capture-keys.json", "gateway", "gateway-key.json", "remote-devices.json"]),
    (Drop, &["skills-imported.staging"]),
    (
        Keep,
        &[
            "settings.json", "providers.json", "projects.json", "allow-list.json", "allow-list-rules-backup.json", "check-approvals.json", "mcp.json", "triggers.json", "mail-watch.json", "markets.json",
            "market-rules.json", "skill-projects.json", "skill-sources.json", "telegram.json", "telegram-strangers.json", "telegram-pins.json", "telegram-unanswered.json", "agents", "coders",
            "workflows", "memory", "memory.bak-*", "models", "skills", "skills-imported",
        ],
    ),
];

const DATA: &[(Class, &[&str])] = &[
    (Key, &["models/router.key", "migrations/*/backup"]),
    (
        Drop,
        &[
            "logs", "mcp-logs", "task-out", "screenshots", "prompt-cache", "research", "training/env", "training/cache", "training/work", "models/router-xdg", "models/router-no-cache",
            "models/presets.ini", "models/router.json", "memory-vectors.json", "footprint-sweep.json", "heartbeat", "last-kernel", "listen-start.stamp", "window.json", "screen-watch.json",
            "netguard-sniffer.json", "app-profile", "widget-profile", "window-profile", "reader-profile", "browser-profile",
        ],
    ),
    (Fetch, &["llama", "speech", "ocr", "skill-sources"]),
    (Db, &["tracker.sqlite", "usage.sqlite", "net.sqlite", "markets.sqlite", "seccheck/seccheck.sqlite"]),
    (
        Keep,
        &[
            "sessions", "audit.jsonl", "audit.*.jsonl", "changes", "alerts.json", "tasks.json", "tickets", "ticket-signals.json", "desk", "triggers", "mail-watch", "runs", "outcomes.json", "scorecard.jsonl",
            "scorecard.backfilled", "review", "self", "comparisons", "evalsets", "backtests", "recordings", "answers", "plans", "widgets", "diagrams", "deep-research", "coders", "readiness", "sentinel", "migrations",
            "skill-usage.json", "code-graph.json", "capture-items.json", "push-addresses.json", "reader-sites.json", "calendar-state.json", "calls.json", "health-weekly-history.json", "training",
            "models/*.json", "models/root.json.previous", "models/modelfiles",
            // The security checks (security-checks.md section 9): the database is a `Db` above, the evidence files are kept as they are.
            "seccheck",
        ],
    ),
];

/// Endings that say what a file is, whatever its folder.
const LEFTOVERS: &[&str] = &[".tmp", "-wal", "-shm", ".partial"];
/// Files of a model: `Fetch` above this size, wherever they lie.
const MODEL_FILES: &[&str] = &[".gguf", ".safetensors", ".bin"];
const MODEL_BYTES: u64 = 50 << 20;

/// `a*b` against one name.
fn name_fits(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        Some((a, b)) => name.len() >= a.len() + b.len() && name.starts_with(a) && name.ends_with(b),
        None => pattern == name,
    }
}

/// Whether `rel` is the entry `pattern`, or lies in it.
fn fits(pattern: &str, rel: &str) -> bool {
    let mut names = rel.split('/');
    pattern.split('/').all(|p| names.next().is_some_and(|n| name_fits(p, n)))
}

/// Whether `rel` is a folder on the way to a deeper entry of the table (`migrations/x` for `migrations/*/backup`): it is walked, not judged.
fn on_the_way(table: &[(Class, &[&str])], rel: &str) -> bool {
    let n = rel.split('/').count();
    table.iter().flat_map(|(_, names)| names.iter()).any(|p| p.split('/').count() > n && rel.split('/').zip(p.split('/')).all(|(r, p)| name_fits(p, r)))
}

/// The name a record had before KAgent moved it aside as unreadable: `gateway-key.json` becomes `gateway-key.damaged` (`remote/key.rs`,
/// `remote/devices.rs`, `capture/keys.rs`, `agent_api/tokens.rs`). The copy still holds what the record held, so it has the record's class
/// when that is `Key`; any other one stays a name the table does not know, and is named.
///
/// The other names stores give such a copy are read too, so a record of keys that is ever set aside that way stays out as well:
/// `x.json.bad`, `x.json.bad.N` (`readiness/store.rs`), `x.json.damaged` and `x.json.damaged-<time>` (`tickets/signals/record.rs`,
/// `bots/unanswered.rs`, `local_models/preset_ids.rs`).
fn set_aside(rel: &str) -> Option<String> {
    if let Some(stem) = rel.strip_suffix(".damaged") {
        return Some(if stem.ends_with(".json") { stem.to_string() } else { format!("{stem}.json") });
    }
    let at = rel.rfind(".json.")?;
    let (was, mark) = (&rel[..at + 5], &rel[at + 6..]);
    let numbered = |rest: &str| rest.is_empty() || rest.strip_prefix('.').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let aside = mark.strip_prefix("bad").is_some_and(numbered) || mark.strip_prefix("damaged-").is_some_and(|t| !t.is_empty() && !t.contains('/'));
    aside.then(|| was.to_string())
}

/// The class of `path` (`config/...` or `data/...`), `None` when the table does not know it. `size`: of a file.
pub fn class(path: &str, size: Option<u64>) -> Option<Class> {
    let (area, rel) = path.split_once('/')?;
    let table = if area == "config" { CONFIG } else { DATA };
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if let Some(bytes) = size {
        if name.ends_with(".secret") {
            return Some(Key);
        }
        if LEFTOVERS.iter().any(|e| name.ends_with(e)) {
            return Some(Drop);
        }
        if bytes > MODEL_BYTES && MODEL_FILES.iter().any(|e| name.to_ascii_lowercase().ends_with(e)) {
            return Some(Fetch);
        }
    }
    let listed = |rel: &str| table.iter().find(|(_, names)| names.iter().any(|p| fits(p, rel))).map(|(c, _)| *c);
    let found = listed(rel).or_else(|| set_aside(rel).filter(|was| listed(was) == Some(Key)).map(|_| Key));
    found.or_else(|| (size.is_none() && on_the_way(table, rel)).then_some(Keep))
}

/// Why an entry of a class that stays out is not in the backup.
pub fn why(class: Class) -> &'static str {
    match class {
        Key => "a key or a list of who may use KAgent",
        Fetch => "can be downloaded again",
        _ => "made again by itself, or a sign-in of KAgent's own browser",
    }
}

#[cfg(test)]
#[path = "tests_stores.rs"]
mod tests;
