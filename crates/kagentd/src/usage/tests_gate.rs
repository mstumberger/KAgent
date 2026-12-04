//! Skipping an entry that is out, and the reserve for unattended work (routes.md section 6), with a fake clock: the usage hub is the
//! route book's gate, the limits are what the answers said.

use std::sync::{Arc, Mutex, RwLock};

use chrono::{DateTime, Duration, TimeZone, Utc};
use kagent_core::agent::routes::{Routes, WalkAsk};
use kagent_providers::usage::{Limit, Observation, Source, Unit, UsageSink};
use serde_json::json;
use tokio::sync::broadcast;

use super::store::Counters;
use super::UsageHub;
use crate::routes::RouteBook;
use crate::settings::Settings;

struct Rig {
    _dir: tempfile::TempDir,
    hub: Arc<UsageHub>,
    book: Arc<RouteBook>,
    now: Arc<Mutex<DateTime<Utc>>>,
    models: [String; 3],
}

fn t(h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 29, h, m, 0).unwrap()
}

/// A hub and a book over two providers; the first has a second key named `work`. The clock is 08:00 UTC.
fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(kagent_providers::ProviderStore::load(dir.path().join("providers.json"), kagent_providers::ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let g = providers.add_from_template("gemini", None, None, Some("g-key-AAAA-1111".into()), Default::default(), None).unwrap();
    let n = providers.add_from_template("nvidia", None, None, Some("n-key-BBBB-2222".into()), Default::default(), None).unwrap();
    providers.add_credential("gemini", "work", "w-key-CCCC-3333").unwrap();
    let (gm, nm) = (format!("gemini::{}", g.models[0].id), format!("nvidia::{}", n.models[0].id));
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    let (tx, _rx) = broadcast::channel(16);
    let hub = UsageHub::new(Counters::memory().unwrap(), providers.clone(), settings.clone(), tx);
    let now = Arc::new(Mutex::new(t(8, 0)));
    let clock = now.clone();
    let hub_clock = now.clone();
    hub.set_clock(Arc::new(move || *hub_clock.lock().unwrap()));
    let book = RouteBook::with_clock(settings, providers, Arc::new(move || *clock.lock().unwrap()));
    book.install();
    book.set_gate(hub.clone());
    let work = gm.replacen("gemini::", "gemini#work::", 1);
    Rig { _dir: dir, hub, book, now, models: [gm, work, nm] }
}

impl Rig {
    fn set(&self, patch: serde_json::Value) {
        self.hub.settings.write().unwrap().patch(patch).unwrap();
    }

    fn advance_to(&self, at: DateTime<Utc>) {
        *self.now.lock().unwrap() = at;
    }

    fn route(&self) {
        let [g, _, n] = &self.models;
        self.set(json!({"routing": {"routes": {"main": {"job": "chat", "entries": [{"model": g}, {"model": g, "credential": "work"}, {"model": n}]}}}}));
    }

    fn walk(&self, model: &str, fallback: &str, unattended: bool) -> kagent_core::agent::routes::Walk {
        self.book.walk(&WalkAsk { session_id: "s", turn_id: "t", model_ref: model, fallback_ref: fallback, unattended, project: None })
    }

    fn refs(&self, unattended: bool) -> Vec<String> {
        self.walk("route::main", "", unattended).steps.into_iter().map(|s| s.model_ref).collect()
    }

    /// An answer of `account` that said `limit`.
    fn said(&self, account: &str, limit: Limit) {
        self.hub.observed(account, Observation { status: 429, limits: vec![limit], seen: *self.now.lock().unwrap() });
    }
}

fn out(until: DateTime<Utc>) -> Limit {
    Limit::new("rpd", "Requests per day", Some(50), Some(50), Unit::Requests, Some(until), Source::Provider)
}

#[test]
fn an_entry_that_is_out_is_skipped_before_a_request_until_its_reset() {
    let r = rig();
    r.route();
    assert_eq!(r.refs(false), r.models.to_vec(), "nothing said: the order as written");
    r.said("gemini", out(t(9, 0)));
    assert_eq!(r.refs(false), [r.models[1].clone(), r.models[2].clone()], "the default key is out, the work key is its own account");
    let w = r.walk("route::main", "", false);
    assert!(w.notice.as_deref().is_some_and(|n| n.contains("is out of Requests per day until") && n.contains("answering with")), "{:?}", w.notice);
    r.said("gemini#work", out(t(9, 30)));
    assert_eq!(r.refs(false), [r.models[2].clone()]);
    *r.now.lock().unwrap() = t(9, 0) + Duration::seconds(1);
    assert_eq!(r.refs(false), [r.models[0].clone(), r.models[2].clone()], "the first reset: back on top, nothing was cleared by hand");
    *r.now.lock().unwrap() = t(9, 31);
    assert_eq!(r.refs(false), r.models.to_vec());
}

#[test]
fn a_limit_that_is_not_out_does_not_skip_an_entry() {
    let r = rig();
    r.route();
    r.said("gemini", Limit::new("rpd", "Requests per day", Some(49), Some(50), Unit::Requests, Some(t(9, 0)), Source::Provider));
    assert_eq!(r.refs(false)[0], r.models[0], "98 % is nearly out, not out");
}

#[test]
fn the_old_fallback_model_takes_over_before_the_request_when_the_brain_is_out() {
    let r = rig();
    r.said("gemini", out(t(9, 0)));
    let w = r.walk(&r.models[0], &r.models[2], false);
    assert_eq!(w.steps.iter().map(|s| s.model_ref.clone()).collect::<Vec<_>>(), [r.models[2].clone()]);
    let notice = w.notice.unwrap();
    assert!(notice.contains("(Google Gemini) is out of Requests per day until") && notice.contains("(NVIDIA"), "{notice}");
}

#[test]
fn a_route_with_everything_out_ends_the_turn_with_the_reset_times() {
    let r = rig();
    r.route();
    for account in ["gemini", "gemini#work", "nvidia"] {
        r.said(account, out(t(10, 0)));
    }
    let w = r.walk("route::main", "", false);
    assert!(w.steps.is_empty());
    let said = w.refuse.unwrap();
    assert!(said.starts_with("route main has nothing to answer with now: ") && said.matches("is out of Requests per day until").count() == 3, "{said}");
    // A plain model that is out and has no fallback: the same.
    assert!(r.walk(&r.models[0], "", false).refuse.is_some());
    assert!(!said.contains("CCCC") && !said.contains("AAAA"), "never a key: {said}");
}

#[test]
fn a_walk_refused_by_limits_leaves_a_note_with_the_earliest_reset_for_a_workflow_once() {
    let r = rig();
    r.route();
    assert!(r.book.limit_seen("s").is_none(), "nothing refused, nothing said");
    r.said("gemini", out(t(10, 0)));
    r.said("gemini#work", out(t(9, 30)));
    r.said("nvidia", out(t(11, 0)));
    assert!(r.walk("route::main", "", true).refuse.is_some());
    let seen = r.book.limit_seen("s").expect("a limit");
    assert_eq!(seen.until, Some(t(9, 30)), "the earliest reset among the entries");
    assert!(seen.said.contains("is out of Requests per day until"), "{}", seen.said);
    assert!(r.book.limit_seen("s").is_none(), "given up once");
    // One entry with no known reset: the reset is unknown, never the others' time.
    r.said("nvidia", Limit::new("rpd", "Requests per day", Some(50), Some(50), Unit::Requests, None, Source::Provider));
    r.said("gemini", out(t(10, 0)));
    r.said("gemini#work", out(t(10, 0)));
    r.advance_to(t(8, 0));
    assert!(r.walk("route::main", "", true).refuse.is_some());
    let seen = r.book.limit_seen("s");
    assert!(seen.is_some(), "still a limit");
}

#[test]
fn a_quota_failure_that_ends_the_turn_is_a_limit_with_the_reset_the_limits_give_that_entry() {
    let r = rig();
    r.route();
    r.said("gemini", out(t(10, 0)));
    r.book.failed("s2", "t", &r.models[0], "quota", None);
    let seen = r.book.limit_seen("s2").unwrap();
    assert_eq!(seen.until, Some(t(10, 0)));
    // A failure that moved the turn on, or another class, is not a limit; an answer clears the note.
    r.book.failed("s3", "t", &r.models[0], "quota", Some(&r.models[2]));
    r.book.failed("s3", "t", &r.models[0], "down", None);
    assert!(r.book.limit_seen("s3").is_none());
    r.book.failed("s4", "t", &r.models[2], "quota", None);
    assert_eq!(r.book.limit_seen("s4").map(|l| l.until), Some(None), "no limit known for this entry: no reset time");
    r.book.failed("s5", "t", &r.models[2], "quota", None);
    r.book.answered("s5", "t", &r.models[2]);
    assert!(r.book.limit_seen("s5").is_none());
}

#[test]
fn the_reserve_holds_unattended_work_back_and_not_the_owners_own_turn() {
    let r = rig();
    r.route();
    // 91 of 100 used: over the default reserve of 10 %.
    r.said("gemini", Limit::new("rpd", "Requests per day", Some(91), Some(100), Unit::Requests, Some(t(9, 0)), Source::Provider));
    assert_eq!(r.refs(false)[0], r.models[0], "the owner's turn uses it");
    let w = r.walk("route::main", "", true);
    assert_eq!(w.steps.iter().map(|s| s.model_ref.clone()).collect::<Vec<_>>(), [r.models[1].clone(), r.models[2].clone()], "unattended work leaves the last part");
    assert!(w.notice.as_deref().is_some_and(|n| n.contains("is kept for you: Requests per day is at 91 %")), "{:?}", w.notice);
    // Under the reserve: both use it. Exactly at 90 %: held back (at or above 100 - reserve).
    r.said("gemini", Limit::new("rpd", "Requests per day", Some(89), Some(100), Unit::Requests, Some(t(9, 0)), Source::Provider));
    assert_eq!(r.refs(true)[0], r.models[0]);
    r.said("gemini", Limit::new("rpd", "Requests per day", Some(90), Some(100), Unit::Requests, Some(t(9, 0)), Source::Provider));
    assert_eq!(r.refs(true)[0], r.models[1]);
    // The reserve is a setting: 0 switches it off, 50 keeps half.
    r.set(json!({"usage": {"reservePct": 0}}));
    assert_eq!(r.refs(true)[0], r.models[0]);
    r.set(json!({"usage": {"reservePct": 50}}));
    r.said("gemini", Limit::new("rpd", "Requests per day", Some(50), Some(100), Unit::Requests, Some(t(9, 0)), Source::Provider));
    assert_eq!(r.refs(true)[0], r.models[1]);
    assert_eq!(r.refs(false)[0], r.models[0]);
    // After the reset the reserve is gone with the limit.
    *r.now.lock().unwrap() = t(9, 1);
    assert_eq!(r.refs(true)[0], r.models[0]);
}

#[test]
fn a_limit_with_no_total_is_out_or_not_never_a_reserve_question() {
    let r = rig();
    r.route();
    r.said("gemini", Limit::new("rate", "Rate limit", None, None, Unit::Requests, Some(t(8, 5)), Source::Provider));
    assert_eq!(r.refs(false)[0], r.models[1], "a bare retry-after is out until its time");
    *r.now.lock().unwrap() = t(8, 6);
    assert_eq!(r.refs(true)[0], r.models[0]);
}

#[test]
fn a_known_limit_the_owner_typed_skips_and_reserves_like_the_providers_own() {
    let r = rig();
    r.route();
    let g = r.models[0].split("::").nth(1).unwrap().to_string();
    r.set(json!({"usage": {"knownLimits": {"gemini": [{"window": "day", "unit": "requests", "total": 10}]}}}));
    let used = |account: &str, n: u64| {
        for _ in 0..n {
            r.hub.counted(account, &g, kagent_core::model::CallSource::Chat, &kagent_core::protocol::Usage::default());
        }
    };
    used("gemini", 9);
    assert_eq!(r.refs(false)[0], r.models[0]);
    assert_eq!(r.refs(true)[0], r.models[1], "9 of 10 is the reserve's 90 %");
    used("gemini", 1);
    assert_eq!(r.refs(false)[0], r.models[1], "10 of 10: out until the day ends");
    assert_eq!(r.refs(true)[0], r.models[1], "the work key counts its own requests against its own copy of the limit");
}

#[test]
fn the_counters_follow_the_hubs_clock_and_not_the_wall_clock() {
    let r = rig();
    r.route();
    let g = r.models[0].split("::").nth(1).unwrap().to_string();
    r.set(json!({"usage": {"knownLimits": {"gemini": [{"window": "day", "unit": "requests", "total": 2}]}}}));
    let count = |n: u64| {
        for _ in 0..n {
            r.hub.counted("gemini", &g, kagent_core::model::CallSource::Chat, &kagent_core::protocol::Usage::default());
        }
    };
    count(2);
    assert_eq!(r.refs(false)[0], r.models[1], "two of two on the rig's day: out");
    // The next day by the rig's clock (a long way from the wall clock): the day window is empty again.
    *r.now.lock().unwrap() = t(8, 0) + Duration::days(40);
    assert_eq!(r.refs(false)[0], r.models[0], "a new day by the hub's clock");
    count(2);
    assert_eq!(r.refs(false)[0], r.models[1], "counted on that day, whatever the wall clock says");
    assert_eq!(r.hub.now(), t(8, 0) + Duration::days(40));
}
