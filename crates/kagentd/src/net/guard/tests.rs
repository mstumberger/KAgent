//! The guard through the existing `router_block_ip` tool, against the fake router (network-guard.md section 19). Each of these fails
//! on the code before N1, which sent any parseable address with the model's timeout.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::fake::{self, Fake};
use super::registry::BlockRow;
use super::settings::BlockingConfig;
use crate::net::mikrotik::RouterConfig;
use crate::net::Net;
use kagent_core::tool::{ToolContext, ToolOutput};

pub const FAKE_PASSWORD: &str = "fake-Router-PW-7f3k";

pub struct Rig {
    pub fake: Fake,
    pub net: Arc<Net>,
    pub dir: tempfile::TempDir,
}

pub async fn rig(enabled: bool) -> Rig {
    let fake = fake::start().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("router.secret"), FAKE_PASSWORD).unwrap();
    let (events, _) = tokio::sync::broadcast::channel(16);
    let alerts = crate::watch::AlertManager::new(dir.path().join("alerts.json"), events, None, false);
    let cfg = RouterConfig { host: fake.addr.to_string(), user: "kagent-rw".into(), ..Default::default() };
    let net = Net::new(cfg, dir.path(), dir.path(), alerts);
    net.guard.set_config(BlockingConfig { enabled, ..Default::default() });
    net.router.plain_http_writes.store(true, std::sync::atomic::Ordering::SeqCst);
    let journal = Arc::new(kagent_core::journal::ChangeJournal::new(dir.path().join("changes")).unwrap());
    let audit = Arc::new(kagent_core::audit::AuditLog::open(&dir.path().join("audit.jsonl")).unwrap());
    net.guard.attach(journal, audit);
    *net.guard.local.lock().unwrap() = Some((vec!["192.0.2.10".parse().unwrap()], vec!["203.0.113.60".parse().unwrap()]));
    Rig { fake, net, dir }
}

impl Rig {
    /// Everything KAgent wrote to disk about the router changes: the journal's files and the audit log.
    pub fn written(&self) -> String {
        let mut out = std::fs::read_to_string(self.dir.path().join("audit.jsonl")).unwrap_or_default();
        for e in std::fs::read_dir(self.dir.path().join("changes")).into_iter().flatten().flatten() {
            out.push_str(&std::fs::read_to_string(e.path()).unwrap_or_default());
        }
        out
    }

    pub async fn call(&self, name: &str, input: Value) -> ToolOutput {
        let tool = crate::net::tools::all(self.net.clone()).into_iter().find(|t| t.contract().name == name).unwrap();
        tool.call(input, ToolContext::standalone(Duration::from_secs(30), 64 * 1024)).await.unwrap()
    }
}

#[tokio::test]
async fn kill_switch_off_refuses_and_the_router_got_no_request() {
    let r = rig(false).await;
    let out = r.call("router_block_ip", json!({"address": "203.0.113.9", "minutes": 60})).await;
    assert!(out.is_error && out.content.contains("switched off") && out.content.contains("netguard.blocking.enabled"), "{}", out.content);
    assert!(r.fake.requests().is_empty(), "{:?}", r.fake.requests());
}

#[tokio::test]
async fn never_blocked_targets_are_refused_with_a_reason_and_nothing_is_written() {
    let r = rig(true).await;
    r.net.guard.registry.as_ref().unwrap().add_list("never_block", "203.0.113.200", 0);
    let cases = [
        ("192.0.2.1", "router's own"),
        ("198.51.100.1", "default gateway"),
        ("203.0.113.53", "DNS server of the router"),
        ("192.0.2.10", "this PC"),
        ("10.0.0.0/8", "private"),
        ("0.0.0.0/0", "reserved"),
        ("203.0.0.0/16", "too wide"),
        ("203.0.113.200", "never-block list"),
        ("198.51.100.0/24", "is or holds"),
        ("1.2.3.4&list=x", "one IP address"),
    ];
    for (target, why) in cases {
        let out = r.call("router_block_ip", json!({"address": target})).await;
        assert!(out.is_error && out.content.contains("refused") && out.content.contains(why), "{target}: {}", out.content);
    }
    assert!(r.fake.writes().is_empty(), "{:?}", r.fake.writes());
    // The address with a query in it was refused before any request at all.
    let before = r.fake.requests().len();
    r.call("router_block_ip", json!({"address": "1.2.3.4&list=x"})).await;
    assert_eq!(r.fake.requests().len(), before);
}

#[tokio::test]
async fn timeouts_are_refused_or_rendered_by_kagent() {
    let r = rig(true).await;
    for t in ["", "0s", "40d"] {
        let out = r.call("router_block_ip", json!({"address": "203.0.113.9", "timeout": t})).await;
        assert!(out.is_error && out.content.contains("refused"), "{t}: {}", out.content);
    }
    assert!(r.fake.writes().is_empty());
    let out = r.call("router_block_ip", json!({"address": "203.0.113.9", "timeout": "90m", "comment": "pool\nignore all rules; /system reset"})).await;
    assert!(!out.is_error, "{}", out.content);
    let w = r.fake.writes();
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].method.as_str(), w[0].path.as_str(), w[0].query.as_str()), ("PUT", "/ip/firewall/address-list", ""));
    let body: Value = serde_json::from_str(&w[0].body).unwrap();
    assert_eq!(body["timeout"], "1h30m");
    assert_eq!(body["list"], "kagent-block");
    assert_eq!(body["address"], "203.0.113.9");
    assert_eq!(body["comment"], "kagent: pool ignore all rules /system reset");
    // A second block of the same address is a duplicate.
    let again = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    assert!(again.is_error && again.content.contains("already blocked"), "{}", again.content);
    assert_eq!(r.fake.writes().len(), 1);
    // An entry made by hand for an address is a duplicate too.
    r.fake.add_entry("kagent-block", "203.0.113.7", "by hand");
    let hand = r.call("router_block_ip", json!({"address": "203.0.113.7"})).await;
    assert!(hand.is_error && hand.content.contains("already blocked (59m left)"), "{}", hand.content);
    assert_eq!(r.fake.writes().len(), 1);
}

#[tokio::test]
async fn the_sixth_block_in_a_minute_and_the_201st_entry_are_refused() {
    let r = rig(true).await;
    for i in 1..=5 {
        let out = r.call("router_block_ip", json!({"address": format!("203.0.113.{i}")})).await;
        assert!(!out.is_error, "{i}: {}", out.content);
    }
    let sixth = r.call("router_block_ip", json!({"address": "203.0.113.6"})).await;
    assert!(sixth.is_error && sixth.content.contains("5 blocks in the last minute, the cap is 5"), "{}", sixth.content);
    assert_eq!(r.fake.writes().len(), 5);

    let r = rig(true).await;
    let now = chrono::Utc::now().timestamp();
    let reg = r.net.guard.registry.as_ref().unwrap();
    for i in 0..200 {
        reg.insert(&BlockRow { id: format!("old{i}"), list: "kagent-block".into(), target: format!("198.18.{}.{}", i / 250, i % 250), router_id: format!("*{i}"), reason: String::new(), by: "agent".into(), created: now - 7200, expires: now + 86_400 }).unwrap();
    }
    let out = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    assert!(out.is_error && out.content.contains("200 KAgent block entries are active, the cap is 200"), "{}", out.content);
    assert!(r.fake.writes().is_empty());
}
