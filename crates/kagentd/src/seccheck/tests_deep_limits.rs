//! The limits of a deep audit (security-checks.md sections 21.1 and 21.4, rule A5): requests, time, spending, and what one answer may ask for.

use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

use kagent_core::agent::spend::Priced;
use kagent_core::model::ModelRequest;
use kagent_core::protocol::Role;
use serde_json::json;

use super::checks::Outcome;
use super::deep_ask::{Limits, AUDIT_MINUTES_MAX, AUDIT_REQUESTS_MAX};
use super::deep_tools::{LIST, READ};
use super::test_deep_rig::*;
use super::tests_code_runs::planted;

const APP: &str = "import db\n\ndef order(id):\n    return db.get(id)\n";

fn limits(requests: u32) -> Limits {
    Limits { requests, time: Duration::from_secs(60) }
}

#[tokio::test]
async fn the_limits_are_constants_and_a_run_that_ends_early_says_so() {
    assert_eq!((AUDIT_REQUESTS_MAX, AUDIT_MINUTES_MAX), (200, 30));
    let asks = |r: &kagent_core::model::ModelRequest, _| match (second(r), r.tools.is_empty()) {
        (true, _) => text(KEEP),
        (_, true) => text(NONE),
        _ => calls(&[(LIST, json!({}))]),
    };
    // A model that never stops reading, and a caller that asks for more than is allowed.
    let a = audit_with(limits(100_000), asks);
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    let (outcome, note) = a.ran(&t).await;
    assert!(outcome == Outcome::Ran && note.contains("5 of 5") && a.requests() <= 200, "{note}");
    // One area is finished, then the requests are gone.
    let a = audit_with(limits(25), asks);
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    let (outcome, note) = a.ran(&t).await;
    assert!(outcome == Outcome::Ran && note.starts_with("partial: the limit of model requests was reached") && a.requests() == 25, "{note}");
    assert_eq!(a.r.sec.store.last_of(&t.id, "deep-audit").unwrap().map(|(_, _, partial)| partial), Some(true));
    assert!(a.r.sec.not_checked(|_| true).unwrap().iter().any(|l| l.ends_with("work: the deep audit ended early")));
    // None is: nothing is said of the repository.
    let a = audit_with(limits(3), asks);
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    assert_eq!(a.ran(&t).await.0, Outcome::Failed("the limit of model requests was reached".into()));
    let a = audit_with(Limits { requests: 200, time: Duration::ZERO }, asks);
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    assert!(matches!(a.ran(&t).await.0, Outcome::Failed(_)));
    assert_eq!(a.requests(), 0);
}

#[tokio::test]
async fn the_time_ends_a_request_that_is_going_on() {
    let a = audit_with(Limits { requests: 200, time: Duration::from_millis(1500) }, |_, _| text(NONE));
    a.model.hangs.store(true, SeqCst);
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    assert_eq!(a.ran(&t).await.0, Outcome::Failed("the time was over".into()));
}

#[tokio::test]
async fn the_spend_caps_and_the_ask_line_end_it_without_a_card() {
    for (line, cap) in [(Some(1), None), (None, Some(1))] {
        let a = audit(|_, _| text(NONE));
        *a.purse.price.lock().unwrap() = Priced::Input(3_000_000);
        {
            let mut caps = a.purse.caps.lock().unwrap();
            (caps.ask_per_request, caps.per_day) = (line, cap);
        }
        let t = planted(&a.r, "work", &[("app.py", APP)]);
        assert_eq!(a.ran(&t).await.0, Outcome::Failed("a spending limit was reached (Settings -> Usage)".into()));
        assert_eq!(a.requests(), 0);
    }
}

/// `n` candidates, each with a line of its own from line `first`.
fn several(first: usize, n: usize) -> String {
    let one = |line: usize| json!({"file": "app.py", "from": line, "to": line, "class": "sql-injection", "claim": "no check"});
    json!({"findings": (first..first + n).map(one).collect::<Vec<_>>()}).to_string()
}

fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("line_{i} = {i}\n")).collect()
}

#[tokio::test]
async fn two_hundred_requests_are_the_most_whatever_the_model_and_the_caller_do() {
    // Every area reads to its last request and reports five, every second look reads to its last, and every tenth request fails.
    let a = audit_with(limits(100_000), |r: &ModelRequest, n| match (n.is_multiple_of(10), r.tools.is_empty(), second(r)) {
        (true, ..) => anyhow::bail!("busy"),
        (_, false, _) => calls(&[(LIST, json!({}))]),
        (_, true, true) => text(KEEP),
        (_, true, false) => text(&several(1 + n, 5)),
    });
    let t = planted(&a.r, "work", &[("app.py", &lines(400))]);
    let (outcome, note) = a.ran(&t).await;
    assert_eq!((outcome, a.requests()), (Outcome::Ran, 200), "{note}");
    assert!(note.starts_with("partial: the limit of model requests was reached; 4 of 5 areas read, 200 of at most 200 model requests used"), "{note}");
}

#[tokio::test]
async fn thirty_minutes_are_the_most_whatever_the_caller_asks_for() {
    let a = audit_with(Limits { requests: 200, time: Duration::from_secs(100 * 3600) }, |r: &ModelRequest, _| if r.tools.is_empty() { text(NONE) } else { calls(&[(LIST, json!({}))]) });
    // Four minutes an answer, each inside the time of one request: the eighth is cut off by the end of the run.
    *a.model.slow.lock().unwrap() = Some(Duration::from_secs(240));
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    assert_eq!(a.ran(&t).await.0, Outcome::Failed("the time was over".into()));
    assert_eq!(a.requests(), 8);
    assert_eq!(a.r.sec.deep_limit(), Duration::from_secs(31 * 60));
}

#[tokio::test]
async fn a_cap_reached_on_the_way_ends_the_run() {
    let a = audit(|r: &ModelRequest, _| if first_area(r) { text(&several(1, 1)) } else if second(r) { text(KEEP) } else { text(NONE) });
    *a.purse.price.lock().unwrap() = Priced::Input(1);
    a.purse.each.store(1000, SeqCst);
    a.purse.caps.lock().unwrap().per_day = Some(3500);
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    let (outcome, note) = a.ran(&t).await;
    // 1000 after each answer: the fifth request would begin with 4000 spent.
    assert!(outcome == Outcome::Ran && a.requests() == 4, "{} {note}", a.requests());
    assert!(note.starts_with("partial: a spending limit was reached (Settings -> Usage); 3 of 5 areas read"), "{note}");
    assert_eq!(a.found(&t).len(), 1, "what survived is kept");
}

#[tokio::test]
async fn one_answer_has_six_calls_five_candidates_and_sixty_lines_each() {
    let a = audit(|r: &ModelRequest, _| match (second(r), first_area(r), r.messages.len()) {
        (true, ..) => text(KEEP),
        (_, true, 1) => calls(&vec![(READ, json!({"path": "app.py", "from": 1, "to": 1})); 8]),
        (_, true, _) => text(&several(1, 7)),
        _ if r.messages[0].content.contains("The area: passwords") => {
            let one = |from: usize, to: usize| json!({"file": "app.py", "from": from, "to": to, "class": "sql-injection", "claim": "no check"});
            text(&json!({"findings": [one(1, 60), one(1, 61)]}).to_string())
        }
        _ => text(NONE),
    });
    let t = planted(&a.r, "work", &[("app.py", &lines(100))]);
    let (_, note) = a.ran(&t).await;
    let asked = a.model.asked.lock().unwrap();
    let answers: Vec<&str> = asked[1].messages.iter().filter(|m| m.role == Role::Tool).map(|m| m.content.as_str()).collect();
    assert_eq!((answers.len(), answers.iter().filter(|m| m.contains("line_1 = 1")).count(), answers.iter().filter(|m| **m == "not done: at most 6 calls in one answer.").count()), (8, 6, 2));
    // Five of the seven, and the one of sixty lines.
    assert_eq!(asked.iter().filter(|r| second(r)).count(), 6);
    assert!(note.contains("6 kept, 1 dropped; 2 more candidates than are looked at"), "{note}");
}
