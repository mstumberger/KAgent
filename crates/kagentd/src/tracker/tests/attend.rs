//! The switching question and the current ticket, through a whole `Tracker` on the fake desktop.

use std::sync::atomic::Ordering;
use std::sync::RwLock;

use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::*;
use crate::settings::Settings;

pub struct TRig {
    pub t: Arc<Tracker>,
    pub fake: Arc<Fake>,
    pub env: Arc<FakeEnv>,
    rx: broadcast::Receiver<AgentEvent>,
    pub now: i64,
    pub local: NaiveDateTime,
    _dir: tempfile::TempDir,
}

/// A tracker that is on, with a work folder that holds a repository `kagent` on the branch `KA-31-tracker`.
pub fn rig(patch: Value) -> TRig {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("CyberGrid/kagent");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/KA-31-tracker\n").unwrap();
    let mut settings = Settings::defaults();
    settings.patch(json!({"tracker": {"enabled": true, "workFolders": [dir.path().join("CyberGrid").display().to_string()]}})).unwrap();
    settings.patch(patch).unwrap();
    let (tx, rx) = broadcast::channel(64);
    let fake = Arc::new(Fake::default());
    let env = Arc::new(FakeEnv::default());
    let t = Tracker::new(Arc::new(Store::memory().unwrap()), Arc::new(RwLock::new(settings)), tx, fake.clone(), Arc::new(|t: &str| t.to_string()), env.clone());
    TRig { t, fake, env, rx, now: 1_000_000, local: monday_ten(), _dir: dir }
}

impl TRig {
    pub async fn step(&mut self, secs: i64, scene: Scene) {
        self.now += secs;
        self.local += chrono::Duration::seconds(secs);
        self.fake.set(scene);
        self.t.step(self.now, self.local).await;
    }

    /// `minutes` of samples every 5 seconds in `scene`.
    pub async fn work(&mut self, minutes: i64, scene: Scene) {
        for _ in 0..minutes * 12 {
            self.step(5, scene.clone()).await;
        }
    }

    /// The notices sent since the last look, whole.
    pub fn notice_events(&mut self) -> Vec<AgentEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            if matches!(ev, AgentEvent::Notice { .. }) {
                out.push(ev);
            }
        }
        out
    }

    pub fn notices(&mut self) -> Vec<(String, Vec<String>, Option<u64>)> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            if let AgentEvent::Notice { text, actions, ms, .. } = ev {
                out.push((text, actions.into_iter().map(|a| a.label).collect(), ms));
            }
        }
        out
    }
}

fn ide() -> Scene {
    at("jetbrains-idea", "kagent \u{2013} main.rs")
}

#[tokio::test]
async fn the_question_is_a_notice_with_three_buttons_and_asked_once() {
    let mut r = rig(json!({}));
    r.t.set_current(Some("KA-30")).unwrap();
    r.work(4, ide()).await;
    assert!(r.notices().iter().all(|n| !n.0.contains("seem to be")), "not before five minutes");
    r.work(2, ide()).await;
    let asked: Vec<_> = r.notices().into_iter().filter(|n| n.0.contains("seem to be")).collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].0, "You seem to be on KA-31 now. Switch the timer?");
    assert_eq!(asked[0].1, ["Switch", "Stay", "Not work"]);
    assert_eq!(asked[0].2, Some(600_000), "it stays until it is let go");
    assert_eq!(r.env.notes.lock().unwrap().len(), 1, "and a desktop notification says it too");
    assert!(r.env.said.lock().unwrap().is_empty(), "never spoken by default");
    // While it is open nothing more is asked, and the status carries it.
    r.work(3, ide()).await;
    assert!(r.notices().iter().all(|n| !n.0.contains("seem to be")));
    assert!(r.t.view().await["question"]["text"].as_str().unwrap().contains("KA-31"));
}

#[tokio::test]
async fn switch_makes_the_evidence_ticket_current_and_is_never_asked_again() {
    let mut r = rig(json!({}));
    r.t.set_current(Some("KA-30")).unwrap();
    r.work(6, ide()).await;
    let id = r.t.question().unwrap().id;
    assert!(r.t.answer("other", "switch").is_err(), "only the open question can be answered");
    assert!(r.t.answer(&id, "maybe").is_err());
    r.t.answer(&id, "switch").unwrap();
    assert_eq!(r.t.current().map(|c| c.0), Some("KA-31".into()));
    assert!(r.t.question().is_none());
    assert!(r.t.answer(&id, "switch").is_err(), "once");
    r.work(40, ide()).await;
    assert!(r.notices().iter().filter(|n| n.0.contains("seem to be")).count() <= 1, "no second question for the ticket it is on");
    assert_eq!(r.t.view().await["currentTicket"]["key"], "KA-31");
}

#[tokio::test]
async fn stay_keeps_the_time_on_the_current_ticket_and_the_evidence_is_not_asked_about_again() {
    let mut r = rig(json!({}));
    r.t.set_current(Some("KA-30")).unwrap();
    r.work(6, ide()).await;
    let id = r.t.question().unwrap().id;
    r.t.answer(&id, "stay").unwrap();
    assert_eq!(r.t.current().map(|c| c.0), Some("KA-30".into()));
    r.notices();
    r.work(60, ide()).await;
    assert!(r.notices().iter().all(|n| !n.0.contains("seem to be")), "an hour on the same branch: not asked again");
    let blocks = r.t.day_blocks(0, i64::MAX).unwrap();
    assert!(!blocks.is_empty());
    assert!(blocks.iter().all(|b| b["ticket"] == "KA-30" && b["source"] == "chosen"), "{blocks:?}");
}

#[tokio::test]
async fn not_work_marks_the_time_and_no_answer_is_no_change() {
    let mut r = rig(json!({}));
    r.work(6, ide()).await;
    assert_eq!(r.t.question().unwrap().text, "You seem to be on KA-31 now. Start the timer on it?", "no current ticket yet");
    let id = r.t.question().unwrap().id;
    r.t.answer(&id, "notwork").unwrap();
    assert!(r.t.current().is_none(), "not work starts nothing");
    let blocks = r.t.day_blocks(0, i64::MAX).unwrap();
    assert!(blocks.iter().all(|b| b["notWork"] == true && b["ticket"].is_null()), "{blocks:?}");
    // No answer: the question goes after ten minutes and nothing changed.
    let mut r = rig(json!({}));
    r.t.set_current(Some("KA-30")).unwrap();
    r.work(6, ide()).await;
    r.work(12, ide()).await;
    assert_eq!(r.t.current().map(|c| c.0), Some("KA-30".into()), "unanswered: no change");
}

#[tokio::test]
async fn never_while_a_call_is_detected_and_asked_when_it_is_over() {
    let mut r = rig(json!({}));
    r.t.set_current(Some("KA-30")).unwrap();
    r.work(3, ide()).await;
    r.work(10, at("zoom", "Zoom Meeting")).await;
    assert!(r.notices().iter().all(|n| !n.0.contains("seem to be")), "not during the call");
    r.work(1, ide()).await;
    assert_eq!(r.notices().iter().filter(|n| n.0.contains("seem to be")).count(), 1, "asked as soon as the call is over");
}

#[tokio::test]
async fn it_is_spoken_only_when_the_owner_turned_both_switches_and_never_in_a_call() {
    for (patch, spoken) in [
        (json!({}), false),
        (json!({"tracker": {"switch": {"spoken": true}}}), false),
        (json!({"tracker": {"switch": {"spoken": true, "notificationOnly": false}}}), true),
    ] {
        let mut r = rig(patch);
        r.env.voice.store(true, Ordering::SeqCst);
        r.t.set_current(Some("KA-30")).unwrap();
        r.work(6, ide()).await;
        assert_eq!(!r.env.said.lock().unwrap().is_empty(), spoken);
    }
    // Both switches on, a call detected: never spoken (asked after it, as a notice).
    let mut r = rig(json!({"tracker": {"switch": {"spoken": true, "notificationOnly": false}}}));
    r.env.voice.store(true, Ordering::SeqCst);
    r.work(3, ide()).await;
    r.work(10, at("zoom", "Zoom Meeting")).await;
    assert!(r.env.said.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_ticket_of_a_block_comes_from_the_branch_then_the_title_then_the_tickets_in_progress() {
    let mut r = rig(json!({}));
    r.work(5, ide()).await;
    let b = r.t.day_blocks(0, i64::MAX).unwrap();
    assert_eq!((b[0]["ticket"].as_str(), b[0]["source"].as_str()), (Some("KA-31"), Some("branch")));
    // No branch key: the project's most recent in-progress ticket, found by the folder.
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("CyberGrid/web");
    std::fs::create_dir_all(plain.join(".git")).unwrap();
    std::fs::write(plain.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let mut w = rig(json!({"tracker": {"workFolders": [dir.path().join("CyberGrid").display().to_string()]}}));
    w.env.progress.lock().unwrap().push((plain.display().to_string(), "WEB-7".into()));
    w.work(5, at("jetbrains-idea", "web \u{2013} index.ts")).await;
    let b = w.t.day_blocks(0, i64::MAX).unwrap();
    assert_eq!((b[0]["ticket"].as_str(), b[0]["source"].as_str()), (Some("WEB-7"), Some("in progress")));
    // The ticket's total for today, and no title in it.
    let day = r.t.ticket_day("ka-31", None);
    assert!(day.is_ok());
    let total = r.t.ticket_day("KA-31", Some("1970-01-12")).unwrap();
    assert!(total["seconds"].as_i64().unwrap() > 0, "{total}");
    assert!(!total.to_string().contains("main.rs"));
}

#[tokio::test]
async fn the_current_ticket_is_a_key_and_can_be_cleared() {
    let r = rig(json!({}));
    assert!(r.t.set_current(Some("not a key")).is_err());
    assert!(r.t.set_current(Some("KA-")).is_err());
    r.t.set_current(Some(" cyb-1234 ")).unwrap();
    assert_eq!(r.t.current().map(|c| c.0), Some("CYB-1234".into()));
    r.t.set_current(None).unwrap();
    assert!(r.t.current().is_none());
}
