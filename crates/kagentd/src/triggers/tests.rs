//! The triggers' tests (triggers.md section 9): temporary folders, a clock that is given.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Local, TimeZone};
use kagent_core::workflow::event::{Event, Outcome, PrEvent};

use super::{Source, Trigger, TriggerPolicy};

mod claim;
mod filter;
mod store;

const HASH: &str = "h1";

struct Rig {
    dir: tempfile::TempDir,
    now: Arc<Mutex<DateTime<Local>>>,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::Builder::new().prefix("kagent-trg-").tempdir().unwrap();
        let now = Arc::new(Mutex::new(Local.with_ymd_and_hms(2026, 6, 15, 12, 0, 0).unwrap()));
        Rig { dir, now }
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("config/triggers.json")
    }
}

fn github() -> Source {
    serde_json::from_value(serde_json::json!({"type": "github", "repositories": ["me/app"], "events": ["pr_opened", "pr_updated", "checks_failed", "review_submitted"]})).unwrap()
}

fn after_run() -> Source {
    Source::Run { workflows: vec![], outcomes: vec![Outcome::Done], project: None }
}

/// No pause and runs that end at once: what a test does not ask about does not stop an event.
fn trigger(source: Source) -> Trigger {
    let policy = TriggerPolicy { cooldown_sec: 0, ..Default::default() };
    Trigger { id: String::new(), name: "look".into(), enabled: false, workflow: "plan-only".into(), definition_hash: HASH.into(), project: "/tmp".into(), goal: "Look at it.".into(), source, policy }
}

/// Pull request 7 with a commit made of `c`.
fn pr(c: char) -> Event {
    Event::Github {
        repository: "me/app".into(),
        number: 7,
        event: PrEvent::PrUpdated,
        branch: "fix/parser".into(),
        commit: c.to_string().repeat(40),
        review: None,
        author: "octocat".into(),
        bot: false,
        draft: false,
        labels: vec![],
        title: "Fix the parser".into(),
    }
}

/// The same record with one field changed.
fn changed(event: &Event, field: &str, value: serde_json::Value) -> Event {
    let mut v = serde_json::to_value(event).unwrap();
    v[field] = value;
    serde_json::from_value(v).unwrap()
}
