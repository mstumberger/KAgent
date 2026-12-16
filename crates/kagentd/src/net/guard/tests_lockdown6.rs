//! The lockdown's IPv6 half (network-guard.md section 22.1): a `::/0` entry in the IPv6 list `kagent-lockdown` with the same timeout,
//! matched by the owner's `/ipv6/firewall/filter` rule. Each fails on the code before the review, which cut IPv4 only while the sheet said
//! every device loses the internet. Fixtures are from documentation, not recorded.

use std::sync::Arc;

use serde_json::{json, Value};

use super::actions::Who;
use super::settings::BlockingConfig;
use super::tests::{rig, Rig};
use super::{lockdown, LOCKDOWN_LIST};
use crate::net::allow::allowed_write;
use crate::net::mikrotik::RouterConfig;
use crate::net::Net;

const V6: &str = "/ipv6/firewall/address-list";

fn rules(r: &Rig, v6: bool) {
    let rule = json!([{".id": "*9", "chain": "forward", "action": "drop", "comment": "kagent:lockdown", "disabled": "false"}]);
    let mut s = r.fake.state.lock().unwrap();
    s.fixtures.insert("/ip/firewall/filter".into(), rule.clone());
    if v6 {
        s.fixtures.insert("/ipv6/firewall/filter".into(), rule);
    }
}

fn v4(r: &Rig) -> Vec<Value> {
    r.fake.state.lock().unwrap().lists.iter().filter(|e| e["list"] == LOCKDOWN_LIST).cloned().collect()
}

fn v6(r: &Rig) -> Vec<Value> {
    r.fake.state.lock().unwrap().lists6.iter().filter(|e| e["list"] == LOCKDOWN_LIST).cloned().collect()
}

fn puts(r: &Rig) -> Vec<(String, Value)> {
    r.fake.writes().into_iter().filter(|w| w.method == "PUT").map(|w| (w.path, serde_json::from_str(&w.body).unwrap())).collect()
}

#[tokio::test]
async fn a_lockdown_cuts_ipv6_too_and_end_now_removes_both_entries() {
    let r = rig(true).await;
    rules(&r, true);
    let d = lockdown::start(&r.net, Some(15), &Who::owner()).await.unwrap();
    assert!(d.ok && d.text.contains("IPv4 and IPv6"), "{}", d.text);
    let p = puts(&r);
    assert_eq!(p.len(), 2, "{p:?}");
    assert_eq!((p[0].0.as_str(), p[0].1["address"].as_str()), ("/ip/firewall/address-list", Some("0.0.0.0/0")));
    assert_eq!((p[1].0.as_str(), p[1].1["list"].as_str(), p[1].1["address"].as_str(), p[1].1["timeout"].as_str()), (V6, Some(LOCKDOWN_LIST), Some("::/0"), Some("15m")));
    assert!(p[1].1["comment"].as_str().unwrap().starts_with("kagent: "));
    let s = lockdown::status(&r.net).await;
    assert_eq!((s["active"].as_bool(), s["ipv6"]["active"].as_bool(), s["ipv6"]["rule"].as_bool()), (Some(true), Some(true), Some(true)), "{s}");
    // A hand-made entry of the IPv6 list stays; End now deletes exactly KAgent's two.
    let hand = r.fake.add_entry6(LOCKDOWN_LIST, "2001:db8::/32", "made by hand");
    let mine6 = v6(&r).into_iter().find(|e| e["address"] == "::/0").unwrap()[".id"].as_str().unwrap().to_string();
    let e = lockdown::end(&r.net, &Who::owner()).await.unwrap();
    assert!(e.ok && e.removed == 2, "{}", e.text);
    let deletes: Vec<String> = r.fake.writes().into_iter().filter(|w| w.method == "DELETE").map(|w| w.path).collect();
    assert_eq!(deletes.len(), 2, "{deletes:?}");
    assert!(deletes.contains(&format!("{V6}/{mine6}")), "{deletes:?}");
    assert!(v4(&r).is_empty());
    assert_eq!(v6(&r).iter().map(|e| e[".id"].as_str().unwrap().to_string()).collect::<Vec<_>>(), vec![hand]);
    // An IPv6 entry on, of anyone: a lockdown is on, no second one.
    let why = lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err();
    assert!(why.contains("already on"), "{why}");
}

#[tokio::test]
async fn without_the_ipv6_rule_it_starts_and_says_plainly_that_ipv6_is_not_cut() {
    let r = rig(true).await;
    rules(&r, false);
    let owner = "owner-token-0123456789".to_string();
    let app = axum::Router::new().nest("/api", crate::server::guard_api(super::http_owner::routes::<()>(r.net.clone()), Arc::new(owner.clone())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let dry: Value = reqwest::Client::new().post(format!("{base}/api/netguard/lockdown")).bearer_auth(&owner).json(&json!({"dryRun": true})).send().await.unwrap().json().await.unwrap();
    server.abort();
    assert_eq!((dry["ok"].as_bool(), dry["ipv6"].as_bool()), (Some(true), Some(false)), "the sheet is told: {dry}");
    let d = lockdown::start(&r.net, None, &Who::owner()).await.unwrap();
    assert!(d.ok && d.text.contains("IPv6 traffic is NOT cut") && !d.text.contains("IPv4 and IPv6"), "{}", d.text);
    assert_eq!(puts(&r).len(), 1, "only the IPv4 entry");
    let s = lockdown::status(&r.net).await;
    assert_eq!((s["active"].as_bool(), s["ipv6"]["active"].as_bool(), s["ipv6"]["rule"].as_bool()), (Some(true), Some(false), Some(false)), "{s}");
}

#[tokio::test]
async fn when_one_half_fails_it_says_exactly_which_half_is_on() {
    // The IPv6 write fails: only IPv4 is cut, and it says so.
    let r = rig(true).await;
    rules(&r, true);
    r.fake.state.lock().unwrap().fail_put6 = Some((500, json!({"error": 500, "message": "Internal Server Error", "detail": "no ipv6 package"})));
    let d = lockdown::start(&r.net, None, &Who::owner()).await.unwrap();
    assert!(d.text.contains("ONLY IPv4 is cut") && !d.text.contains("IPv4 and IPv6"), "{}", d.text);
    assert_eq!((v4(&r).len(), v6(&r).len()), (1, 0));
    let s = lockdown::status(&r.net).await;
    assert_eq!((s["active"].as_bool(), s["ipv6"]["active"].as_bool()), (Some(true), Some(false)), "{s}");
    // The IPv4 write fails: no IPv6 entry is sent alone.
    let r = rig(true).await;
    rules(&r, true);
    r.fake.state.lock().unwrap().fail_put = Some((500, json!({"error": 500, "message": "Internal Server Error"})));
    let d = lockdown::start(&r.net, None, &Who::owner()).await.unwrap();
    assert!(!d.ok && d.text.contains("FAILED"), "{}", d.text);
    assert!(puts(&r).iter().all(|(p, _)| p != V6), "no IPv6 half alone: {:?}", puts(&r));
    // The IPv6 write timed out after it was applied: looked up, recorded once, the cut is whole.
    let r = rig(true).await;
    rules(&r, true);
    r.fake.state.lock().unwrap().apply_then_fail6 = Some(504);
    let d = lockdown::start(&r.net, None, &Who::owner()).await.unwrap();
    assert!(d.ok && d.text.contains("IPv4 and IPv6"), "{}", d.text);
    r.fake.state.lock().unwrap().apply_then_fail6 = None;
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err().contains("already on"));
    assert_eq!((v4(&r).len(), v6(&r).len()), (1, 1), "never twice");
    assert_eq!(r.net.guard.registry.as_ref().unwrap().counts(chrono::Utc::now().timestamp()).active, 2);
}

#[tokio::test]
async fn after_a_restart_both_halves_are_read_from_the_router_and_end_now_removes_both() {
    let r = rig(true).await;
    rules(&r, true);
    assert!(lockdown::start(&r.net, Some(10), &Who::owner()).await.unwrap().ok);
    {
        let mut s = r.fake.state.lock().unwrap();
        s.lists.iter_mut().for_each(|e| e["timeout"] = json!("7m30s"));
        s.lists6.iter_mut().for_each(|e| e["timeout"] = json!("7m29s"));
    }
    let alerts = crate::watch::AlertManager::new(r.dir.path().join("alerts2.json"), tokio::sync::broadcast::channel(16).0, None, false);
    let again = Net::new(RouterConfig { host: r.fake.addr.to_string(), user: "kagent-rw".into(), ..Default::default() }, r.dir.path(), r.dir.path(), alerts);
    again.set_blocking(BlockingConfig { enabled: true, ..Default::default() });
    again.router.test_plain_http.store(true, std::sync::atomic::Ordering::SeqCst);
    let s = lockdown::status(&again).await;
    assert_eq!((s["secondsLeft"].as_u64(), s["ipv6"]["secondsLeft"].as_u64(), s["ipv6"]["madeByKAgent"].as_bool(), s["madeByKAgent"].as_bool()), (Some(450), Some(449), Some(true), Some(true)), "{s}");
    let e = lockdown::end(&again, &Who::owner()).await.unwrap();
    assert_eq!(e.removed, 2, "{}", e.text);
    assert!(v4(&r).is_empty() && v6(&r).is_empty());
    // The reconcile reads the IPv6 list too: a row whose entry went is ended, not left on.
    assert!(lockdown::start(&r.net, Some(10), &Who::owner()).await.unwrap().ok);
    r.fake.state.lock().unwrap().lists6.clear();
    r.net.reconcile().await;
    assert_eq!(r.net.guard.registry.as_ref().unwrap().counts(chrono::Utc::now().timestamp()).active, 1, "the IPv6 row ended as gone");
}

#[test]
fn the_allowlist_takes_only_the_ipv6_halfs_one_entry() {
    let put = |b: Value| allowed_write("PUT", V6, &b);
    assert!(put(json!({"list": "kagent-lockdown", "address": "::/0", "timeout": "10m", "comment": "kagent: x"})).is_ok());
    assert!(put(json!({"list": "kagent-lockdown", "address": "::/0", "timeout": "1h"})).is_ok());
    for bad in [
        json!({"list": "kagent-lockdown", "address": "2001:db8::/32", "timeout": "10m"}),
        json!({"list": "kagent-lockdown", "address": "0.0.0.0/0", "timeout": "10m"}),
        json!({"list": "kagent-block", "address": "::/0", "timeout": "10m"}),
        json!({"list": "kagent-block", "address": "2001:db8::1", "timeout": "10m"}),
        json!({"list": "kagent-lockdown", "address": "::/0", "timeout": "61m"}),
        json!({"list": "kagent-lockdown", "address": "::/0", "timeout": "4m"}),
        json!({"list": "kagent-lockdown", "address": "::/0"}),
        json!({"list": "kagent-lockdown", "address": "::/0", "timeout": "10m", "disabled": "no"}),
    ] {
        assert!(put(bad.clone()).is_err(), "{bad}");
    }
    assert!(allowed_write("PUT", "/ip/firewall/address-list", &json!({"list": "kagent-lockdown", "address": "::/0", "timeout": "10m"})).is_err());
    assert!(allowed_write("PUT", "/ip/firewall/address-list", &json!({"list": "kagent-block", "address": "::/0", "timeout": "10m"})).is_err());
    assert!(allowed_write("DELETE", &format!("{V6}/*1F"), &Value::Null).is_ok());
    for (m, p) in [("DELETE", "/ipv6/firewall/filter/*1"), ("DELETE", "/ipv6/firewall/address-list/x"), ("POST", V6), ("PATCH", "/ipv6/firewall/address-list/*1F")] {
        assert!(allowed_write(m, p, &json!({})).is_err(), "{m} {p}");
    }
}
