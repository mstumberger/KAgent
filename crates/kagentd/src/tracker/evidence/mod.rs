//! Evidence from other tools (time-tracker.md section 11): read-only collectors that read what git, the shell, the IDE, the browser,
//! agent sessions, Slack huddles, `gh` and the audio server kept about a day, and attach it to that day's blocks. Each collector is its own
//! file with a pure parser; `run.rs` is the pipeline every item passes (hours, scope, exclusions, redaction, limits), `join.rs` puts items
//! into blocks, `store.rs` keeps them. Everything a collector reads is untrusted data.

pub mod agents;
pub mod browser;
pub mod clean;
pub mod gh;
pub mod git;
pub mod http;
pub mod huddles;
pub mod ide;
pub mod join;
pub mod mic;
pub mod run;
pub mod settings;
pub mod shell;
pub mod store;
pub mod sys;
pub mod text;

use serde::Serialize;

use super::settings::TrackerSection;
use sys::Sys;

/// One thing another tool kept: times are unix seconds (`end == start` for a moment).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: i64,
    pub source: String,
    pub kind: String,
    pub start: i64,
    pub end: i64,
    pub title: String,
    pub detail: String,
    pub folder: String,
    /// What makes it the same item on a second run (a hash, a session id, a time and a name).
    #[serde(skip)]
    pub key: String,
}

impl Item {
    pub fn new(source: &str, kind: &str, key: impl Into<String>, start: i64, end: i64, title: impl Into<String>) -> Self {
        Self { source: source.into(), kind: kind.into(), key: key.into(), start, end: end.max(start), title: title.into(), ..Default::default() }
    }
    pub fn folder(mut self, folder: impl Into<String>) -> Self {
        self.folder = folder.into();
        self
    }
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }
}

/// What a collector found: items, or the reason it cannot be read here (never counted as zero).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Items(Vec<Item>),
    Unavailable(String),
}

/// What one run of one collector is told: the machine, the settings and the local day as unix bounds.
pub struct Ctx<'a> {
    pub sys: &'a Sys,
    pub cfg: &'a TrackerSection,
    pub from: i64,
    pub to: i64,
}

/// The collectors, in the order they run, with what each reads (the card shows the second).
pub const COLLECTORS: [(&str, &str); 8] = [
    ("git", "Commits you made in your work folders, with `git log`. Never a fetch."),
    ("shell", "Commands from your fish, bash and zsh history files, with their times. Secrets are removed."),
    ("ide", "Which JetBrains projects were open and when, from the IDE's log."),
    ("browser", "Pages you visited, from a copy of the browser's history. Never cookies or logins; private windows are not in it."),
    ("agents", "Titles, folders and times of Copilot and Claude Code sessions. Never a message."),
    ("huddles", "When a Slack huddle ran, from Slack's own log. Never a message."),
    ("gh", "Pull requests you opened and reviewed that day, with `gh` when it is installed and logged in."),
    ("microphone", "Which program held the microphone and for how long, while the tracker records. Never any audio."),
];

/// Runs the collector of that name.
pub async fn collect(name: &str, ctx: &Ctx<'_>) -> Outcome {
    match name {
        "git" => git::collect(ctx).await,
        "shell" => shell::collect(ctx).await,
        "ide" => ide::collect(ctx).await,
        "browser" => browser::collect(ctx).await,
        "agents" => agents::collect(ctx).await,
        "huddles" => huddles::collect(ctx).await,
        "gh" => gh::collect(ctx).await,
        "microphone" => mic::collect(ctx).await,
        other => Outcome::Unavailable(format!("no collector named {other}")),
    }
}

/// A local wall-clock time as unix seconds.
pub fn local_ts(t: chrono::NaiveDateTime) -> Option<i64> {
    use chrono::TimeZone;
    chrono::Local.from_local_datetime(&t).earliest().map(|d| d.timestamp())
}

/// The repositories at most two levels under the work folders (a folder with `.git`), or the work folder itself; capped.
pub fn repos(cfg: &TrackerSection, limit: usize) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let is_repo = |p: &std::path::Path| p.join(".git").exists();
    for root in super::scope::work_roots(cfg) {
        let mut level = vec![root];
        for depth in 0..3 {
            let mut next = Vec::new();
            for dir in &level {
                if is_repo(dir) {
                    if !out.contains(dir) {
                        out.push(dir.clone());
                    }
                    continue;
                }
                if depth == 2 {
                    continue;
                }
                let Ok(rd) = std::fs::read_dir(dir) else { continue };
                let mut subs: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).collect();
                subs.sort();
                next.extend(subs);
            }
            level = next;
        }
    }
    out.truncate(limit);
    out
}
