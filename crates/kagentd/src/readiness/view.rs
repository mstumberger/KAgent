//! What the watches show: the model's sentence (stored, read only) and the owner's page (`GET /api/readiness`). Only validated parts,
//! fixed words and cleaned names: nothing here reaches a model but `line`.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use crate::local_models::router_binary::Binary;
use super::poll::MAX_CALLS_PER_HOUR;
use super::store::{Watch, WatchState};
use super::verdict::sentence;
use super::Readiness;

/// One watch for a model: the headline, KAgent's task id and the age of its reading. Fixed words with counts, no check name.
pub fn line(w: &Watch, now: DateTime<Utc>) -> String {
    let task = kagent_core::workflow::worktree::clean_line(&w.task, 40);
    let who = format!("{} #{}", w.repo.shown(), w.number);
    let main = match (&w.state, &w.status) {
        (WatchState::Ended { code }, _) => format!("{who} (task {task}): watching ended ({code})"),
        (_, Some(s)) => sentence(&w.repo, w.number, &w.task, s, now),
        (_, None) => format!("{who} (task {task}): not read yet"),
    };
    match &w.state {
        WatchState::Paused { code, .. } => format!("{main}. Watching is paused ({code})."),
        _ => main,
    }
}

/// A watch for the owner's page: the record plus the link KAgent builds, the fixed phrases and the short head.
pub fn watch_json(w: &Watch) -> Value {
    let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.insert("link".into(), Value::String(w.link()));
        o.insert("repoShown".into(), Value::String(w.repo.shown()));
        if let Some(s) = &w.status {
            o.insert("phrases".into(), json!(s.reasons.iter().map(|r| r.phrase()).collect::<Vec<_>>()));
            o.insert("notePhrases".into(), json!(s.notes.iter().map(|n| n.phrase()).collect::<Vec<_>>()));
            o.insert("headShort".into(), Value::String(s.head.chars().take(8).collect()));
        }
    }
    v
}

impl Readiness {
    /// `GET /api/readiness`: the setting, where `gh` is, the calls of the hour and every watch.
    pub fn overview(&self) -> Value {
        let now = self.now();
        let gh = match self.d.runner.binary() {
            Binary::Found(p) => json!({"state": "found", "path": p.to_string_lossy()}),
            Binary::Refused { why, .. } => json!({"state": "refused", "why": why}),
            Binary::Missing => json!({"state": "missing"}),
        };
        let mut g = self.inner.lock().unwrap();
        let (used, resets) = (g.pace.used(now), g.pace.resets_at(now));
        json!({
            "enabled": (self.d.settings)().enabled,
            "ghStatus": gh,
            "calls": {"used": used, "cap": MAX_CALLS_PER_HOUR, "resetsAt": resets},
            "watches": g.file.watches.iter().map(watch_json).collect::<Vec<_>>(),
        })
    }

    /// The watch of a task, if any (ended ones too).
    pub fn watch_of(&self, run: &str, task: &str) -> Option<Watch> {
        let id = format!("{run}/{task}");
        self.inner.lock().unwrap().file.watches.iter().find(|w| w.id == id).cloned()
    }
}
