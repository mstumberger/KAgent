//! The triggers' tests (triggers.md section 9): temporary folders, a clock that is given.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Local, TimeZone};
use kagent_core::workflow::event::Outcome;

use super::{Source, Trigger, TriggerPolicy};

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
