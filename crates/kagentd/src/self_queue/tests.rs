//! The weekend (factory.md sections 10.1 to 10.5) with an injected clock, the desk's fake `claude` (the real program is never started)
//! and temporary folders: plans and no build, once per weekend over a restart and a late start, the caps and the reserve with their reason
//! on the ticket, one outcome, off means off.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, TimeZone};
use serde_json::json;

use super::bar::Built;
use super::{SelfQueue, OFF};
use crate::review::Review;
use crate::tasks::store::{TaskStore, SELF_QUEUE};
use crate::tickets::desk::tests::{rig, Rig};
use crate::tickets::desk::Phase;
use crate::tickets::outcome::{Event, Outcomes};
use crate::tickets::{By, Create, Kind, State, Ticket};

pub fn at(d: u32, h: u32) -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap()
}

/// Saturday 19 December 2026, 08:00.
pub fn saturday() -> DateTime<Local> {
    at(19, 8)
}

pub fn queue_at(r: &Rig, now: DateTime<Local>, built: Built) -> (Arc<SelfQueue>, Arc<Outcomes>) {
    let review = Review::new(r.agent.clone(), r.tickets.clone(), r.settings.clone(), r.dir.path().join("data/review"), r.dir.path().join("data/audit.jsonl"), Arc::new(|t: &str| t.to_string()));
    let q = SelfQueue::new(r.desk.clone(), review, r.tickets.clone(), r.settings.clone(), r.dir.path().join("data/self"), Arc::new(move || now), Arc::new(move || built.clone()));
    q.set_poll(Duration::from_millis(20));
    let outcomes = Outcomes::new(r.tickets.clone(), r.events.clone(), r.dir.path().join("data/outcomes.json"));
    r.desk.attach_outcomes(outcomes.clone());
    q.attach_outcomes(outcomes.clone());
    (q, outcomes)
}

pub fn on(r: &Rig, extra: serde_json::Value) {
    let mut patch = json!({"enabled": true});
    if let (Some(p), Some(e)) = (patch.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    r.settings.write().unwrap().patch(json!({"selfQueue": patch})).unwrap();
}

/// An accepted finding: a ready self ticket in backlog (the desk leaves it alone).
pub fn accepted(r: &Rig, title: &str) -> Ticket {
    let c = Create { project: Some(r.project.to_string_lossy().to_string()), title: title.into(), description: title.into(), state: Some(State::Backlog), labels: vec!["from-review".into()], done_when: vec!["cargo test passes".into()], kind: Some(Kind::SelfWork), ..Default::default() };
    r.tickets.create(c, By::Owner).unwrap()
}

#[tokio::test]
async fn a_weekend_makes_plans_one_at_a_time_tells_once_and_builds_nothing() {
    let r = rig().await;
    on(&r, json!({}));
    let (q, outcomes) = queue_at(&r, saturday(), Built::default());
    let a = accepted(&r, "Stop the looping coder start");
    let b = accepted(&r, "Ask once for one approval");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(r.starts().is_empty(), "an accepted ticket in backlog is not planned before the weekend");
    let line = q.weekend_at(saturday()).await.unwrap();
    assert!(line.contains("planned 2 of 2 self tickets (0 security); nothing was built"), "{line}");
    assert_eq!(r.starts(), ["plan", "plan"], "two plan runs, no edit run: nothing was built");
    for t in [&a, &b] {
        assert_eq!(r.desk.entry(&t.key).phase, Phase::Planned);
        assert!(r.desk.entry(&t.key).build_run.is_none());
    }
    let all = outcomes.all();
    assert_eq!(all.len(), 1, "one outcome, not one per plan: {all:?}");
    assert_eq!(all[0].event, Event::SelfPlans);
    assert_eq!(all[0].sentences[0], format!("2 self-improvement plans are ready for your review: {}, {}.", a.key, b.key));
    assert!(all[0].sentences[1].starts_with("Nothing was built; the session review read 0 sessions"), "{:?}", all[0].sentences);
    assert!(all[0].toasted, "no live session: a toast, and it waits for the next live session");
    assert!(!r.notes(&a.key).iter().any(|n| n.starts_with("Outcome:")), "the plans' notes are on the tickets; the outcome is not one per ticket");
}

#[tokio::test]
async fn a_restart_and_a_late_start_run_it_once_and_a_monday_start_not_at_all() {
    let r = rig().await;
    on(&r, json!({}));
    let t = accepted(&r, "Fix the double approval");
    let (q, _) = queue_at(&r, saturday(), Built::default());
    q.weekend_at(saturday()).await.unwrap();
    r.phase(&t.key, Phase::Planned).await;
    // A restart: a new queue over the same folder, Sunday at ten (the PC was asleep at the slot of the second run).
    let (again, outcomes) = queue_at(&r, at(20, 10), Built::default());
    accepted(&r, "Another one");
    assert_eq!(again.weekend_at(at(20, 10)).await.unwrap_err(), "this weekend ran already (2026-12-19)");
    assert_eq!(r.starts().len(), 1, "nothing ran twice");
    assert_eq!(outcomes.all().len(), 1, "the first run's outcome, read back from the file; no second one");
    // The runner: a slot of Saturday 08:00 claimed on Sunday runs (late, inside its weekend); on Monday it is missed.
    for (now, runs) in [(at(20, 10), true), (at(21, 9), false)] {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::load(dir.path(), tokio::sync::broadcast::channel(8).0, Default::default());
        super::sync_task(&store, &r.settings.read().unwrap().self_queue_config(), at(18, 12));
        let slot = store.builtin(SELF_QUEUE).unwrap().next_run.unwrap();
        assert_eq!(slot, saturday(), "the slot is Saturday at eight");
        let claimed = store.claim(now, 2);
        assert_eq!(claimed.len() == 1, runs, "{now}");
        let t = store.builtin(SELF_QUEUE).unwrap();
        assert!(t.next_run.unwrap() > now, "the next slot is the next Saturday");
    }
}

#[tokio::test]
async fn the_desks_cap_the_plans_per_weekend_and_a_known_limit_stop_it_with_the_reason_on_the_ticket() {
    let r = rig().await;
    on(&r, json!({"plansPerWeekend": 2}));
    r.settings.write().unwrap().patch(json!({"desk": {"plansPerDay": 1}})).unwrap();
    let (q, outcomes) = queue_at(&r, saturday(), Built::default());
    let (a, b, c) = (accepted(&r, "one"), accepted(&r, "two"), accepted(&r, "three"));
    q.weekend_at(saturday()).await.unwrap();
    assert_eq!(r.desk.entry(&a.key).phase, Phase::Planned);
    assert!(r.notes(&b.key).iter().any(|n| n.contains("the most desk.plansPerDay allows")), "{:?}", r.notes(&b.key));
    assert!(r.notes(&c.key).iter().any(|n| n.contains("at most 2 tickets in one run (selfQueue.plansPerWeekend)")), "{:?}", r.notes(&c.key));
    assert_eq!(r.starts().len(), 1);
    let o = &outcomes.all()[0];
    assert!(o.sentences[0].starts_with("1 self-improvement plan is ready") && o.sentences[2].contains("2 more wait:"), "{:?}", o.sentences);
    // The reserve: a Claude Code limit was seen; on "work on your todo" nothing starts and each ticket says why.
    q.limit_seen("usage limit reached: Claude AI usage limit reached|4102444800", chrono::Utc::now());
    r.settings.write().unwrap().patch(json!({"desk": {"plansPerDay": 100}})).unwrap();
    let summary = q.plan_all(10).await;
    assert!(summary.planned.is_empty() && summary.waited.len() == 2, "{summary:?}");
    for t in [&b, &c] {
        assert!(r.notes(&t.key).iter().any(|n| n.starts_with("Waits: Claude Code's usage limit was reached") && n.contains("kept for you until")), "{:?}", r.notes(&t.key));
    }
    assert_eq!(r.starts().len(), 1, "the reserve started nothing");
}

#[tokio::test]
async fn off_means_off_for_the_slot_the_job_and_run_now() {
    let r = rig().await;
    let (q, outcomes) = queue_at(&r, saturday(), Built::default());
    accepted(&r, "one");
    assert!(!q.config().enabled, "off by default");
    assert_eq!(q.weekend_at(saturday()).await.unwrap_err(), OFF);
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::load(dir.path(), tokio::sync::broadcast::channel(8).0, Default::default());
    super::sync_task(&store, &q.config(), at(18, 12));
    assert!(!store.builtin(SELF_QUEUE).unwrap().enabled);
    assert!(store.claim(saturday(), 2).is_empty(), "a switched-off task claims nothing at its slot");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(r.starts().is_empty() && outcomes.all().is_empty(), "nothing ran, nothing was said");
    assert!(q.files.state().last_weekend.is_none(), "an off run marks no weekend");
}

#[tokio::test]
async fn work_on_your_todo_plans_the_ready_self_tickets_at_once_with_one_outcome() {
    let r = rig().await;
    let (q, outcomes) = queue_at(&r, at(16, 15), Built::default());
    let a = accepted(&r, "one");
    let keys = q.plan_now().unwrap();
    assert_eq!(keys, std::slice::from_ref(&a.key));
    assert!(q.plan_now().is_err(), "one at a time");
    r.phase(&a.key, Phase::Planned).await;
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while outcomes.all().is_empty() {
        assert!(std::time::Instant::now() < end, "no outcome");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(outcomes.all().len(), 1);
    assert_eq!(outcomes.all()[0].event, Event::SelfPlans);
    assert_eq!(r.starts(), ["plan"]);
}

#[tokio::test]
async fn work_on_your_todo_from_a_phone_plans_for_that_phone() {
    use kagent_core::audit::remote::{scope, RemoteOrigin};
    let r = rig().await;
    let (q, _outcomes) = queue_at(&r, at(16, 15), Built::default());
    accepted(&r, "one");
    r.tool("exec sleep 60\n");
    let phone = RemoteOrigin { device: "d_a".into(), name: "Pixel".into(), ..Default::default() };
    scope(Some(phone), async { q.plan_now() }).await.unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while r.starts().is_empty() {
        assert!(std::time::Instant::now() < end, "the plan was not started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(r.agent.stop_started_by(&|by| by.is_some_and(|by| by.device == "d_a")).await.runs, 1);
}

#[test]
fn the_weekend_of_a_slot_is_its_saturday_and_sunday() {
    use crate::tasks::store::claim::same_weekend;
    assert!(same_weekend(saturday(), at(20, 23)));
    assert!(same_weekend(saturday(), saturday()));
    assert!(!same_weekend(saturday(), at(21, 0)), "Monday is not the weekend");
    assert!(!same_weekend(saturday(), at(19, 7)), "before the slot");
    assert!(!same_weekend(at(18, 8), at(19, 9)), "a Friday slot has no weekend");
    assert_eq!(super::plan::saturday_of(at(20, 9)), Some(saturday().date_naive()));
    assert_eq!(super::plan::saturday_of(at(17, 9)), None);
}
