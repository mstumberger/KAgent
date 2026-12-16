//! Block, unblock, the write allowlist, HTTPS and the password, against the fake router (network-guard.md sections 5, 6). Each
//! fails on the code before N1: unblock wrote no record, the client could PUT or DELETE any path, the router's error text went out
//! as it was.

use std::io::Write;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::tests::{rig, FAKE_PASSWORD};
use kagent_core::tool::UndoHandler;

#[tokio::test]
async fn unblock_is_journaled_and_audited_and_leaves_what_kagent_did_not_make() {
    let r = rig(true).await;
    let out = r.call("router_block_ip", json!({"address": "203.0.113.9", "minutes": 30})).await;
    assert!(!out.is_error && out.content.contains("undo available"), "{}", out.content);
    let hand = r.fake.add_entry("kagent-block", "203.0.113.9", "by hand");
    let out = r.call("router_unblock_ip", json!({"address": "203.0.113.9"})).await;
    assert!(!out.is_error && out.content.contains("removed 1 block entries") && out.content.contains("not made by KAgent"), "{}", out.content);
    let deletes: Vec<_> = r.fake.writes().into_iter().filter(|w| w.method == "DELETE").collect();
    assert_eq!(deletes.len(), 1);
    assert_ne!(deletes[0].path, format!("/ip/firewall/address-list/{hand}"), "the owner's own entry is left");
    // The read before the delete carried the address as an encoded query value, not in the path.
    assert!(r.fake.requests().iter().any(|q| q.method == "GET" && q.path == "/ip/firewall/address-list" && q.query.contains("address=203.0.113.9")));
    let written = r.written();
    assert!(written.contains("\"tool\": \"router_unblock_ip\"") || written.contains("\"tool\":\"router_unblock_ip\""), "{written}");
    assert!(written.contains("router unblock 203.0.113.9: removed 1"), "{written}");
    let audit = std::fs::read_to_string(r.dir.path().join("audit.jsonl")).unwrap();
    assert_eq!(audit.lines().filter(|l| l.contains("\"containment\"")).count(), 2, "{audit}");
    assert!(audit.contains("\"action\":\"unblock\""), "{audit}");
    // The owner's route may remove the entry the registry does not know.
    let d = super::actions::unblock(&r.net, "203.0.113.9", true, &super::actions::Who::owner()).await.unwrap();
    assert_eq!((d.removed, d.left_unknown), (1, 0));
    assert!(r.fake.state.lock().unwrap().lists.is_empty());
}

#[tokio::test]
async fn unblock_deletes_only_kagents_entry_for_that_address_whatever_the_router_returns() {
    let r = rig(true).await;
    r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    let other = r.fake.add_entry("kagent-block", "203.0.113.10", "owner");
    let scanner = r.fake.add_entry("scanners", "203.0.113.9", "router");
    // A forged registry row naming the owner's entry for another address.
    let now = chrono::Utc::now().timestamp();
    r.net.guard.registry.as_ref().unwrap().insert(&super::registry::BlockRow { id: "forged".into(), list: "kagent-block".into(), target: "203.0.113.9".into(), router_id: other.clone(), reason: String::new(), by: "agent".into(), created: now - 7200, expires: now + 3600 }).unwrap();
    // A router (or a fake) that ignores the query and returns every entry.
    r.fake.state.lock().unwrap().ignore_query = true;
    let d = super::actions::unblock(&r.net, "203.0.113.9", false, &super::actions::Who::owner()).await.unwrap();
    assert_eq!(d.removed, 1, "{}", d.text);
    let left: Vec<String> = r.fake.state.lock().unwrap().lists.iter().map(|e| e[".id"].as_str().unwrap().to_string()).collect();
    assert_eq!(left, vec![other, scanner]);
}

#[tokio::test]
async fn undo_change_of_a_block_removes_exactly_that_block() {
    let r = rig(true).await;
    r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    let change = r.net.guard.journal().unwrap().list(10).into_iter().find(|c| c.tool == "router_block_ip").unwrap();
    let undo = change.undo.clone().unwrap();
    assert_eq!(undo["action"], "netguard");
    let (ok, text) = r.net.undo(&undo).await;
    assert!(ok, "{text}");
    assert!(r.fake.state.lock().unwrap().lists.is_empty());
    let (again, _) = r.net.undo(&undo).await;
    assert!(!again, "nothing left to undo");
}

#[tokio::test]
async fn writes_over_plain_http_are_refused_before_any_request() {
    let r = rig(true).await;
    r.net.router.test_plain_http.store(false, std::sync::atomic::Ordering::SeqCst);
    let out = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    assert!(out.is_error && out.content.contains("need HTTPS"), "{}", out.content);
    let out = r.call("router_unblock_ip", json!({"address": "203.0.113.9"})).await;
    assert!(out.is_error && out.content.contains("need HTTPS"), "{}", out.content);
    // With blocking on, reads over plain HTTP are refused too: they carry the same password.
    let read = r.net.router.get("/ip/firewall/address-list").await.unwrap_err().to_string();
    assert!(read.contains("HTTPS only"), "{read}");
    assert!(r.fake.requests().is_empty());
    // With blocking off, a read over HTTP goes out as before.
    r.net.set_blocking(super::settings::BlockingConfig::default());
    let read = r.call("router_lists", json!({})).await;
    assert!(!read.is_error, "{}", read.content);
    assert_eq!(r.fake.requests().len(), 1);
}

#[tokio::test]
async fn the_client_cannot_write_outside_the_allowlist() {
    let r = rig(true).await;
    let id = r.fake.add_entry("kagent-block", "203.0.113.9", "x");
    let patch = format!("/ip/firewall/address-list/{id}");
    let refused: Vec<(&str, &str, Value)> = vec![
        ("PUT", "/ip/firewall/address-list", json!({"list": "scanners", "address": "203.0.113.9", "timeout": "1h"})),
        ("PUT", "/ip/firewall/address-list", json!({"list": "kagent-block", "address": "203.0.113.9"})),
        ("PUT", "/ip/firewall/address-list", json!({"list": "kagent-block", "address": "203.0.113.9", "timeout": ""})),
        ("PUT", "/ip/firewall/address-list", json!({"list": "kagent-block", "address": "203.0.113.9", "timeout": "1h", "disabled": "yes"})),
        ("PUT", "/ip/firewall/filter", json!({"chain": "input", "action": "accept"})),
        ("PUT", "/user", json!({"name": "x", "group": "full"})),
        ("DELETE", "/ip/firewall/filter/*1", Value::Null),
        ("DELETE", "/ip/firewall/address-list/1", Value::Null),
        ("DELETE", "/ip/firewall/address-list/*1/../../user/*1", Value::Null),
        ("DELETE", "/ip/firewall/address-list/*1?x", Value::Null),
        ("PATCH", &patch, json!({"timeout": "1d"})),
        ("POST", "/system/reboot", json!({})),
        ("POST", "/tool/sniffer/start", json!({"interface": "all"})),
        ("POST", "/tool/sniffer/save", json!({})),
        ("POST", "/system/script/run", json!({".id": "*1"})),
    ];
    for (m, p, b) in &refused {
        assert!(r.net.router.write(m, p, b.clone()).await.is_err(), "{m} {p} must be refused");
        assert!(crate::net::allow::allowed_write(m, p, b).is_err());
    }
    for bad_read in ["/ip/firewall/address-list?list=x", "/ip/firewall/address-list/../../user"] {
        assert!(r.net.router.get(bad_read).await.is_err(), "{bad_read}");
    }
    assert!(r.fake.requests().is_empty(), "a refused write never reaches the router: {:?}", r.fake.requests());
    // The allowed ones.
    for list in crate::net::allow::KAGENT_LISTS {
        // The lockdown's list holds only its one entry (section 22.2).
        let address = if list == "kagent-lockdown" { "0.0.0.0/0" } else { "203.0.113.10" };
        assert!(r.net.router.write("PUT", "/ip/firewall/address-list", json!({"list": list, "address": address, "timeout": "1h", "comment": "kagent: t"})).await.is_ok());
    }
    assert!(r.net.router.write("DELETE", &format!("/ip/firewall/address-list/{id}"), Value::Null).await.is_ok());
    assert_eq!(r.fake.writes().len(), 4);
}

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Capture {
        self.clone()
    }
}

#[tokio::test]
async fn the_router_password_appears_in_no_output_log_or_record() {
    use base64::Engine;
    let logs = Capture::default();
    let sub = tracing_subscriber::fmt().with_writer(logs.clone()).with_max_level(tracing::Level::TRACE).with_ansi(false).finish();
    let _guard = tracing::subscriber::set_default(sub);
    // With one subscriber alive, a log line that another test's thread reaches first is remembered as "nobody listens" for every
    // thread. A second one, kept to the end, makes tracing ask both; then every line already remembered is asked again.
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    let r = rig(true).await;
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("kagent-rw:{FAKE_PASSWORD}"));
    // A router (or something in between) that echoes the credential in its error.
    r.fake.state.lock().unwrap().fail_put = Some((400, json!({"error": 400, "message": "Bad Request", "detail": format!("auth Basic {basic} for kagent-rw:{FAKE_PASSWORD}; pw={FAKE_PASSWORD}")})));
    let block = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    assert!(block.is_error && block.content.contains("FAILED") && block.content.contains("<redacted>"), "{}", block.content);
    let mut outputs = vec![block.content];
    // An error of a read: a path the fake does not answer.
    r.fake.state.lock().unwrap().fixtures.remove("/ip/route");
    let refused = r.call("router_block_ip", json!({"address": "203.0.113.10"})).await;
    outputs.push(refused.content);
    let logged = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("router block of 203.0.113.9:"), "the capture works: {logged}");
    for text in outputs.iter().chain([&r.written(), &logged]) {
        assert!(!text.contains(FAKE_PASSWORD), "the password leaked: {text}");
        assert!(!text.contains(&basic), "the Basic credential leaked: {text}");
    }
}
