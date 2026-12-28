//! The route book (routes.md sections 3 and 7) with a fake clock and real providers: order, cool-down and return, the old
//! `fallbackModel`, credentials by name, the record.

use std::sync::{Arc, Mutex, RwLock};

use chrono::{DateTime, Duration, TimeZone, Utc};
use kagent_core::agent::routes::{Routes, WalkAsk};
use kagent_providers::config::ModelConfigPatch;
use kagent_providers::ProviderStore;
use serde_json::json;

use super::RouteBook;
use crate::settings::Settings;

pub(super) struct Rig {
    pub _dir: tempfile::TempDir,
    pub book: Arc<RouteBook>,
    pub providers: Arc<ProviderStore>,
    pub settings: Arc<RwLock<Settings>>,
    pub now: Arc<Mutex<DateTime<Utc>>>,
}

impl Rig {
    pub fn advance(&self, secs: i64) {
        *self.now.lock().unwrap() += Duration::seconds(secs);
    }

    pub fn route(&self, name: &str, job: &str, entries: serde_json::Value) {
        self.settings.write().unwrap().patch(json!({"routing": {"routes": {name: {"job": job, "entries": entries}}}})).unwrap();
    }

    pub fn walk(&self, model: &str, fallback: &str, unattended: bool) -> kagent_core::agent::routes::Walk {
        self.book.walk(&WalkAsk { session_id: "s", turn_id: "t", model_ref: model, fallback_ref: fallback, unattended, project: None })
    }

    pub fn refs(&self, model: &str, fallback: &str) -> Vec<String> {
        self.walk(model, fallback, false).steps.into_iter().map(|s| s.model_ref).collect()
    }
}

fn row(id: &str) -> kagent_providers::config::ModelEntry {
    kagent_providers::config::ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: ModelConfigPatch::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() }
}

/// Providers `a` (key, models m1 m2), `b` (key, model m1) and `l` (local, no key, model m1).
pub(super) fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    for (name, base, key) in [("A", "https://a.example/v1", Some("a-key-AAAA-0001")), ("B", "https://b.example/v1", Some("b-key-BBBB-0002")), ("L", "http://127.0.0.1:11434/v1", None)] {
        let p = providers.add_from_template("custom", Some(name.into()), Some(base.into()), key.map(str::to_string), Default::default(), None).unwrap();
        providers.update(&p.id, |p| p.models = if name == "A" { vec![row("m1"), row("m2")] } else { vec![row("m1")] }).unwrap();
    }
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    let now = Arc::new(Mutex::new(Utc.with_ymd_and_hms(2026, 11, 29, 8, 0, 0).unwrap()));
    let clock = now.clone();
    let book = RouteBook::with_clock(settings.clone(), providers.clone(), Arc::new(move || *clock.lock().unwrap()));
    book.install();
    Rig { _dir: dir, book, providers, settings, now }
}

#[test]
fn a_walk_is_the_entries_in_their_order_with_their_own_windows() {
    let r = rig();
    r.route("main", "chat", json!([{"model": "custom::m2"}, {"model": "custom-3::m1"}, {"model": "custom-2::m1"}]));
    let w = r.walk("route::main", "", false);
    assert_eq!(w.steps.iter().map(|s| s.model_ref.as_str()).collect::<Vec<_>>(), ["custom::m2", "custom-3::m1", "custom-2::m1"]);
    assert!(w.steps.iter().all(|s| s.context_tokens > 0 && s.max_output_tokens.is_some()), "{:?}", w.steps);
    assert!(w.notice.is_none() && w.refuse.is_none());
    let kinds: Vec<_> = r.book.log(Some("s"), Some("t")).iter().map(|x| (x.kind, x.model.clone())).collect();
    assert_eq!(kinds, [("walk", "route::main".to_string()), ("chose", "custom::m2".to_string())], "recorded on the turn");
    assert!(r.book.log(Some("other"), None).is_empty());
}

#[test]
fn the_old_fallback_model_is_a_route_of_two_and_a_ref_is_there_once() {
    let r = rig();
    assert_eq!(r.refs("custom::m1", "custom-2::m1"), ["custom::m1", "custom-2::m1"]);
    assert_eq!(r.refs("custom::m1", "custom::m1"), ["custom::m1"]);
    assert_eq!(r.refs("custom::m1", ""), ["custom::m1"]);
    r.route("main", "chat", json!([{"model": "custom::m1"}, {"model": "custom-3::m1"}]));
    assert_eq!(r.refs("route::main", "custom::m1"), ["custom::m1", "custom-3::m1"], "a route and a fallback that is one of its entries");
    assert_eq!(r.refs("custom-2::m1", "route::main"), ["custom-2::m1", "custom::m1", "custom-3::m1"]);
}

#[test]
fn a_plain_model_that_cannot_be_used_leaves_the_request_to_fail_with_its_own_error() {
    let r = rig();
    r.providers.update("custom", |p| p.enabled = false).unwrap();
    let w = r.walk("custom::m1", "", false);
    assert!(w.steps.is_empty() && w.refuse.is_none() && w.notice.is_none(), "{w:?}");
    let w = r.walk("custom::m1", "custom-2::m1", false);
    assert_eq!(w.steps.len(), 1);
    assert!(w.notice.as_deref().is_some_and(|n| n.contains("m1 (A) provider switched off - answering with m1 (B)")), "{:?}", w.notice);
}

#[test]
fn an_entry_that_failed_cools_down_doubling_and_the_route_returns_to_it() {
    let r = rig();
    r.route("main", "chat", json!([{"model": "custom::m1"}, {"model": "custom-2::m1"}]));
    r.book.failed("s", "t", "custom::m1", "quota", Some("custom-2::m1"));
    let w = r.walk("route::main", "", false);
    assert_eq!(w.steps.iter().map(|s| s.model_ref.as_str()).collect::<Vec<_>>(), ["custom-2::m1"], "left out while it cools");
    assert!(w.notice.as_deref().is_some_and(|n| n.contains("m1 (A) failed a moment ago - answering with m1 (B)")), "{:?}", w.notice);
    r.advance(59);
    assert_eq!(r.refs("route::main", "").len(), 1, "still cooling at 59 s");
    r.advance(2);
    assert_eq!(r.refs("route::main", ""), ["custom::m1", "custom-2::m1"], "back on top after 60 s, with no timer");
    // Fails again with no answer between: 120 s, then 240 s.
    r.book.failed("s", "t", "custom::m1", "quota", None);
    r.book.failed("s", "t", "custom::m1", "quota", None);
    r.advance(239);
    assert_eq!(r.refs("route::main", "").len(), 1);
    r.advance(2);
    assert_eq!(r.refs("route::main", "").len(), 2);
    // An answer clears the count: the next failure is 60 s again.
    r.book.failed("s", "t", "custom::m1", "quota", None);
    r.book.answered("s", "t", "custom::m1");
    assert_eq!(r.refs("route::main", "").len(), 2, "an answer ends the cool-down");
    r.book.failed("s", "t", "custom::m1", "quota", None);
    r.advance(61);
    assert_eq!(r.refs("route::main", "").len(), 2);
}

#[test]
fn the_cool_down_is_capped_at_half_an_hour_and_a_lone_entry_is_still_asked() {
    let r = rig();
    r.route("main", "chat", json!([{"model": "custom::m1"}, {"model": "custom-2::m1"}]));
    for _ in 0..12 {
        r.book.failed("s", "t", "custom::m1", "down", None);
    }
    r.advance(30 * 60 - 1);
    assert_eq!(r.refs("route::main", "").len(), 1);
    r.advance(2);
    assert_eq!(r.refs("route::main", "").len(), 2, "never more than 30 minutes");
    // When every entry cools down, the turn still asks them in their order (a lone model is not refused for a minute).
    r.book.failed("s", "t", "custom::m1", "down", None);
    r.book.failed("s", "t", "custom-2::m1", "down", None);
    let w = r.walk("route::main", "", false);
    assert_eq!(w.steps.len(), 2);
    assert!(w.refuse.is_none());
}

#[test]
fn a_route_entry_without_a_key_is_skipped_and_a_local_provider_needs_none() {
    let r = rig();
    r.providers.update("custom-2", |p| p.api_key.clear()).unwrap();
    r.route("main", "chat", json!([{"model": "custom-2::m1"}, {"model": "custom-3::m1"}, {"model": "custom::m1"}]));
    let w = r.walk("route::main", "", false);
    assert_eq!(w.steps.iter().map(|s| s.model_ref.as_str()).collect::<Vec<_>>(), ["custom-3::m1", "custom::m1"], "the local one has no key and is used");
    assert!(w.notice.as_deref().is_some_and(|n| n.contains("has no key")), "{:?}", w.notice);
    // A plain model keeps the old rule: asked, and it fails with the provider's own error.
    assert_eq!(r.refs("custom-2::m1", ""), ["custom-2::m1"]);
}

#[test]
fn a_credential_is_picked_by_name_and_its_key_is_never_in_what_is_said() {
    let r = rig();
    r.providers.add_credential("custom", "work", "work-key-ZZZZ-9999").unwrap();
    r.providers.add_credential("custom", "empty", "x").unwrap();
    r.providers.update("custom", |_| {}).unwrap();
    r.route("main", "chat", json!([{"model": "custom::m1", "credential": "work"}, {"model": "custom::m1"}, {"model": "custom-2::m1"}]));
    let w = r.walk("route::main", "", false);
    assert_eq!(w.steps.iter().map(|s| s.model_ref.as_str()).collect::<Vec<_>>(), ["custom#work::m1", "custom::m1", "custom-2::m1"]);
    assert_eq!(r.providers.resolve("custom#work::m1").unwrap().provider.api_key, "work-key-ZZZZ-9999", "the entry reaches its own key");
    r.book.failed("s", "t", "custom#work::m1", "quota", Some("custom::m1"));
    let w = r.walk("route::main", "", false);
    let said = format!("{:?} {:?} {}", w.notice, w.steps, serde_json::to_string(&r.book.log(None, None)).unwrap());
    assert!(said.contains("m1 (A, work) failed a moment ago"), "the credential is named: {said}");
    assert!(!said.contains("ZZZZ") && !said.contains("work-key"), "never the key: {said}");
    assert!(!r.book.view().to_string().contains("ZZZZ"));
    // Its cool-down is its own: the provider's default key is not left out.
    assert_eq!(r.refs("route::main", "")[0], "custom::m1");
}

#[test]
fn the_providers_resolve_a_route_ref_in_the_order_it_is_in_now() {
    let r = rig();
    r.route("main", "chat", json!([{"model": "custom::m1"}, {"model": "custom-2::m1"}]));
    assert_eq!(r.providers.resolve("route::main").unwrap().provider.id, "custom");
    r.book.failed("s", "t", "custom::m1", "quota", None);
    assert_eq!(r.providers.usable("route::main").unwrap().provider.id, "custom-2", "a cooling entry is behind");
    r.book.failed("s", "t", "custom-2::m1", "quota", None);
    assert_eq!(r.providers.usable("route::main").unwrap().provider.id, "custom", "all cooling: the order as written");
    assert!(r.providers.usable("route::nope").is_none());
    r.providers.update("custom", |p| p.enabled = false).unwrap();
    r.providers.update("custom-2", |p| p.enabled = false).unwrap();
    assert_eq!(r.providers.unusable("route::main"), Some("no entry of the route can answer"));
}

#[test]
fn the_view_says_what_each_entry_is_now() {
    let r = rig();
    r.providers.update("custom-2", |p| p.api_key.clear()).unwrap();
    r.route("main", "chat", json!([{"model": "custom::m1"}, {"model": "custom-2::m1"}, {"model": "custom-3::m1"}]));
    r.book.failed("s", "t", "custom::m1", "quota", None);
    let v = r.book.view();
    let states: Vec<_> = v["routes"][0]["entries"].as_array().unwrap().iter().map(|e| e["state"].as_str().unwrap().to_string()).collect();
    assert_eq!(states, ["cooling", "no key", "ready"]);
    assert_eq!(v["routes"][0]["ref"], "route::main");
    assert_eq!(v["routes"][0]["entries"][0]["providerName"], "A");
    assert!(v["routes"][0]["entries"][0]["until"].is_string());
}

#[test]
fn the_record_keeps_the_last_500_and_never_more() {
    let r = rig();
    for i in 0..600 {
        r.book.failed("s", &format!("t{i}"), "custom::m1", "down", None);
    }
    let all = r.book.log(None, None);
    assert_eq!(all.len(), 500);
    assert_eq!(all.last().unwrap().turn_id, "t599");
}

#[test]
fn the_models_list_has_the_routes_for_the_chooser() {
    let r = rig();
    r.route("main", "chat", json!([{"model": "custom::m1", "credential": null}, {"model": "custom-2::m1"}]));
    let list = crate::api::providers::route_list(&r.settings.read().unwrap());
    assert_eq!(list[0]["ref"], "route::main");
    assert_eq!((list[0]["name"].as_str(), list[0]["job"].as_str(), list[0]["entries"].as_array().map(Vec::len)), (Some("main"), Some("chat"), Some(2)));
}
