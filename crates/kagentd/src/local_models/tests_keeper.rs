//! The keeper (docs/specs/footprint.md section 7.4) against a fake Ollama on loopback and an injected clock.

use std::sync::atomic::{AtomicI64, Ordering};

use super::fake::FakeOllama;
use super::keeper::*;
use super::*;

const T0: i64 = 2_000_000_000;

fn rfc(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).unwrap().to_rfc3339()
}

struct Rig {
    keeper: Arc<Keeper>,
    clock: Arc<AtomicI64>,
    fake: FakeOllama,
    settings: Arc<std::sync::RwLock<crate::settings::Settings>>,
}

async fn rig() -> Rig {
    let settings = Arc::new(std::sync::RwLock::new(crate::settings::Settings::defaults()));
    let clock = Arc::new(AtomicI64::new(T0));
    let c = clock.clone();
    let keeper = Keeper::new(settings.clone(), Arc::new(move || c.load(Ordering::SeqCst)));
    Rig { keeper, clock, fake: FakeOllama::start().await, settings }
}

impl Rig {
    fn set(&self, t: i64) {
        self.clock.store(t, Ordering::SeqCst);
    }
    /// A request of KAgent to `model`: begins now, ends after `secs`.
    fn request(&self, model: &str, asked: Option<&str>, native: bool, secs: i64) -> Option<String> {
        let begun = self.keeper.begin(&self.fake.base, model, asked, native);
        self.set(self.clock.load(Ordering::SeqCst) + secs);
        drop(begun.guard);
        begun.send
    }
    fn unloads(&self) -> Vec<serde_json::Value> {
        self.fake.seen_at("/api/generate").iter().map(|s| serde_json::from_str(&s.2).unwrap()).collect()
    }
}

#[test]
fn the_seconds_follow_the_caller_the_setting_and_the_battery() {
    assert_eq!((seconds(None, 10, false), seconds(Some("30s"), 10, false), seconds(None, 0, false), seconds(Some("junk"), 10, false)), (600, 30, 0, 600));
    assert_eq!((seconds(None, 10, true), seconds(Some("5s"), 10, true), seconds(None, 0, true)), (30, 5, 0));
}

#[tokio::test]
async fn a_native_request_sends_the_keep_alive_and_the_model_is_unloaded_after_idle_when_only_kagent_used_it() {
    let r = rig().await;
    r.fake.load("qwen:7b", 4_000_000_000);
    assert_eq!(r.request("qwen:7b", None, true, 5), Some("600s".into()), "a conversation keeps it 10 minutes");
    let ended = T0 + 5;
    r.fake.expires("qwen:7b", &rfc(ended + 600));
    // Not yet: the keep-alive is not over.
    assert!(r.keeper.run_due(ended + 600).await.is_empty() && r.fake.is_loaded("qwen:7b"));
    // Over (plus the grace): Ollama still lists it, with the expiry KAgent expects: nobody else asked.
    let gone = r.keeper.run_due(ended + 600 + GRACE).await;
    assert_eq!(gone, ["qwen:7b"]);
    assert!(!r.fake.is_loaded("qwen:7b"));
    assert_eq!(r.unloads(), [serde_json::json!({"model": "qwen:7b", "keep_alive": 0})], "the documented unload: no prompt");
    assert!(r.keeper.snapshot().0.is_empty(), "it is forgotten");
    assert!(r.keeper.snapshot().1[0].what.contains("nobody else asked since"));
}

#[tokio::test]
async fn a_model_another_program_used_after_kagent_is_left_alone() {
    let r = rig().await;
    r.fake.load("qwen:7b", 1);
    r.request("qwen:7b", None, true, 5);
    // Another client asked 100 s later with Ollama's default: the expiry is not the one KAgent made.
    r.fake.expires("qwen:7b", &rfc(T0 + 105 + 300));
    assert!(r.keeper.run_due(T0 + 5 + 600 + GRACE).await.is_empty());
    assert!(r.fake.is_loaded("qwen:7b") && r.unloads().is_empty());
    assert!(r.keeper.snapshot().1[0].what.contains("another program"));
    assert!(r.keeper.snapshot().0.is_empty());
    // And one that asked with a SHORTER keep-alive than KAgent's (an earlier expiry) is told the same way.
    r.request("qwen:7b", None, true, 5);
    r.fake.expires("qwen:7b", &rfc(T0 + 700));
    assert!(r.keeper.run_due(T0 + 5 + 5 + 600 + GRACE + 20).await.is_empty() && r.fake.is_loaded("qwen:7b"));
}

#[tokio::test]
async fn a_model_kagent_never_asked_for_is_never_touched_and_nothing_goes_while_a_request_runs() {
    let r = rig().await;
    r.fake.load("other-programs-model:1b", 1);
    r.fake.load("qwen:7b", 1);
    assert!(r.keeper.run_due(T0 + 99_999).await.is_empty());
    assert!(r.fake.is_loaded("other-programs-model:1b"));
    // A request in flight is not due, however late it is.
    let begun = r.keeper.begin(&r.fake.base, "qwen:7b", None, true);
    assert!(r.keeper.run_due(T0 + 99_999).await.is_empty() && r.fake.is_loaded("qwen:7b"));
    drop(begun.guard);
    r.fake.expires("qwen:7b", &rfc(T0 + 600));
    assert_eq!(r.keeper.run_due(T0 + 600 + GRACE).await, ["qwen:7b"]);
    assert!(r.fake.is_loaded("other-programs-model:1b"), "only what KAgent asked for");
}

#[tokio::test]
async fn unload_idle_off_unloads_nothing_and_a_task_that_ended_lets_its_model_go_at_once() {
    let r = rig().await;
    r.fake.load("qwen:7b", 1);
    r.request("qwen:7b", Some("30s"), true, 2);
    r.fake.expires("qwen:7b", &rfc(T0 + 2 + 30));
    r.settings.write().unwrap().extra.insert("footprint".into(), serde_json::json!({"unloadIdle": false}));
    assert!(r.keeper.run_due(T0 + 2 + 30 + GRACE).await.is_empty() && r.fake.is_loaded("qwen:7b"));
    r.settings.write().unwrap().extra.insert("footprint".into(), serde_json::json!({"unloadIdle": true}));
    // A scheduled task ran: its model is due now, not after 10 minutes.
    r.request("qwen:7b", None, true, 3);
    r.fake.expires("qwen:7b", &rfc(T0 + 2 + 3 + 600));
    assert!(r.keeper.run_due(T0 + 5).await.is_empty(), "a conversation's model waits for its time");
    r.keeper.task_ended(T0);
    assert_eq!(r.keeper.run_due(T0 + 5).await, ["qwen:7b"]);
}

#[tokio::test]
async fn on_battery_a_request_keeps_the_model_30_seconds() {
    let r = rig().await;
    r.keeper.set_battery(Arc::new(|| true));
    assert_eq!(r.request("qwen:7b", None, true, 1), Some("30s".into()));
    r.keeper.set_battery(Arc::new(|| false));
    assert_eq!(r.request("qwen:7b", None, true, 1), Some("600s".into()));
}

#[tokio::test]
async fn the_v1_route_sends_nothing_and_learns_the_servers_default_to_tell_other_programs() {
    let r = rig().await;
    r.fake.load("qwen:7b", 1);
    // Right after our request Ollama's own default (5 minutes) is the expiry.
    r.fake.expires("qwen:7b", &rfc(T0 + 5 + 300));
    assert_eq!(r.request("qwen:7b", None, false, 5), None, "the /v1 route takes no field");
    for _ in 0..200 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if r.keeper.snapshot().1.is_empty() && !r.fake.seen_at("/api/ps").is_empty() {
            break;
        }
    }
    // The model is still loaded at the due time with the expiry KAgent expects (ended + 300): only we used it.
    assert_eq!(r.keeper.run_due(T0 + 5 + 600 + GRACE).await, ["qwen:7b"]);
    // Another program in between: a different expiry, left alone.
    r.fake.load("qwen:7b", 1);
    r.request("qwen:7b", None, false, 5);
    r.fake.expires("qwen:7b", &rfc(T0 + 5 + 700));
    assert!(r.keeper.run_due(T0 + 10_000).await.is_empty() && r.fake.is_loaded("qwen:7b"));
}

#[tokio::test]
async fn where_it_cannot_be_told_the_model_is_unloaded_and_the_note_says_so() {
    let r = rig().await;
    r.fake.load("qwen:7b", 1);
    // No expiry at all (a server that does not report one), and the /v1 route.
    r.request("qwen:7b", None, false, 5);
    assert_eq!(r.keeper.run_due(T0 + 5 + 600 + GRACE).await, ["qwen:7b"]);
    assert!(r.keeper.snapshot().1[0].what.contains("cannot be told"), "{:?}", r.keeper.snapshot().1);
}
