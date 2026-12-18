//! The review notice (time-tracker.md section 13.6): once a day at `reviewAt` on a work day while the tracker is on, and it only opens the
//! Time view: its one button names a view, never a route, and nothing is spoken or logged.

use kagent_core::protocol::AgentEvent;
use serde_json::json;

use super::attend::rig;
use super::*;

fn reviews(evs: Vec<AgentEvent>) -> Vec<AgentEvent> {
    evs.into_iter().filter(|e| matches!(e, AgentEvent::Notice { key: Some(k), .. } if k == "tracker:review")).collect()
}

#[tokio::test]
async fn the_review_notice_comes_once_at_its_time_and_only_opens_the_day() {
    let mut r = rig(json!({"tracker": {"worklog": {"reviewAt": "10:03"}, "jira": {"logging": true}, "breaks": {"stretch": {"on": false, "min": 50}, "eyes": {"on": false, "min": 20}}}}));
    r.env.voice.store(true, std::sync::atomic::Ordering::SeqCst);
    r.work(2, at("konsole", "~")).await;
    assert!(reviews(r.notice_events()).is_empty(), "not before 10:03");
    r.work(3, at("konsole", "~")).await;
    let got = reviews(r.notice_events());
    assert_eq!(got.len(), 1, "{got:?}");
    let AgentEvent::Notice { text, action, actions, .. } = &got[0] else { unreachable!() };
    assert_eq!(text, "Shall we go through today's hours?");
    assert!(action.is_none() && actions.len() == 1, "one button");
    assert_eq!((actions[0].label.as_str(), actions[0].path.as_str()), ("Review the day", "/time"));
    assert!(!actions[0].path.starts_with("/api/"), "it opens a view and posts nothing");
    assert_eq!(actions[0].body, json!({"open": "2026-11-30"}), "the day it is about");
    assert!(r.env.notes.lock().unwrap().iter().any(|(_, b)| b.contains("go through today's hours")), "a desktop notification too");
    assert!(r.env.said.lock().unwrap().iter().all(|s| !s.contains("hours")), "never spoken");
    r.work(5, at("konsole", "~")).await;
    assert!(reviews(r.notice_events()).is_empty(), "once a day");
}

#[tokio::test]
async fn no_review_notice_when_it_is_off_on_a_day_off_or_with_the_tracker_off() {
    for (patch, when) in [
        (json!({"tracker": {"worklog": {"reviewAt": ""}}}), "empty: no notice"),
        (json!({"tracker": {"worklog": {"reviewAt": "10:01"}, "workDays": [6, 7]}}), "not a work day"),
        (json!({"tracker": {"worklog": {"reviewAt": "10:01"}, "enabled": false}}), "the tracker is off"),
    ] {
        let mut r = rig(patch);
        r.work(3, at("konsole", "~")).await;
        assert!(reviews(r.notice_events()).is_empty(), "{when}");
    }
}
