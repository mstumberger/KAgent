//! The lockdown against the fake router (network-guard.md section 22.8). Each fails on the code before N8, which had no lockdown, let
//! any address into `kagent-lockdown` and never read that list back. Fixtures are from documentation, not recorded.

use std::sync::Arc;

use serde_json::{json, Value};

use super::actions::Who;
use super::settings::BlockingConfig;
use super::tests::{rig, Rig};
use super::{lockdown, LOCKDOWN_LIST};
use crate::net::allow::allowed_write;
use crate::net::mikrotik::RouterConfig;
use crate::net::Net;

/// The owner pasted the lockdown line of the setup (section 18).
fn with_rule(r: &Rig) {
    r.fake.state.lock().unwrap().fixtures.insert("/ip/firewall/filter".into(), json!([{".id": "*9", "chain": "forward", "action": "drop", "comment": "kagent:lockdown", "disabled": "false"}]));
}

fn entries(r: &Rig) -> Vec<Value> {
    r.fake.state.lock().unwrap().lists.iter().filter(|e| e["list"] == LOCKDOWN_LIST).cloned().collect()
}

#[tokio::test]
async fn a_lockdown_is_refused_without_the_rule_without_the_router_with_the_switch_off_and_out_of_range() {
    let off = rig(false).await;
    with_rule(&off);
    let why = lockdown::start(&off.net, None, &Who::owner()).await.unwrap_err();
    assert!(why.contains("switched off"), "{why}");
    assert!(off.fake.requests().is_empty(), "nothing reached the router: {:?}", off.fake.requests());

    let r = rig(true).await;
    for m in [4, 61, 0, -5] {
        let why = lockdown::start(&r.net, Some(m), &Who::owner()).await.unwrap_err();
        assert!(why.contains("5 to 60 minutes"), "{m}: {why}");
    }
    assert!(r.fake.requests().is_empty(), "minutes are checked before any request");
    // No rule on the router: a lockdown would cut nothing.
    let why = lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err();
    assert!(why.contains("kagent:lockdown") && why.contains("would cut nothing") && why.contains("nothing was sent"), "{why}");
    // The router does not answer the rule read.
    with_rule(&r);
    r.fake.state.lock().unwrap().fixtures.remove("/ip/firewall/raw");
    let why = lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err();
    assert!(why.contains("does not answer") && why.contains("nothing was sent"), "{why}");
    assert!(r.fake.writes().is_empty(), "no write in any refusal: {:?}", r.fake.writes());
}

#[tokio::test]
async fn a_lockdown_is_one_entry_with_a_timeout_and_end_now_deletes_exactly_it() {
    let r = rig(true).await;
    with_rule(&r);
    // Any entry of the list, KAgent's or not, means a lockdown is on: no second one.
    r.fake.add_entry(LOCKDOWN_LIST, "192.0.2.0/24", "made by hand");
    let why = lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err();
    assert!(why.contains("already on"), "{why}");
    r.fake.state.lock().unwrap().lists.clear();
    let d = lockdown::start(&r.net, Some(15), &Who::owner()).await.unwrap();
    assert!(d.ok && !d.block_id.is_empty(), "{}", d.text);
    let writes = r.fake.writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    let body: Value = serde_json::from_str(&writes[0].body).unwrap();
    assert_eq!((body["list"].as_str(), body["address"].as_str(), body["timeout"].as_str()), (Some(LOCKDOWN_LIST), Some("0.0.0.0/0"), Some("15m")));
    assert!(body["comment"].as_str().unwrap().starts_with("kagent: "));
    let again = lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err();
    assert!(again.contains("already on"), "{again}");
    // A hand-made entry of the list now stands next to KAgent's: End now leaves it.
    let other = r.fake.add_entry(LOCKDOWN_LIST, "192.0.2.0/24", "made by hand");
    let mine = entries(&r).into_iter().find(|e| e["address"] == "0.0.0.0/0").unwrap()[".id"].as_str().unwrap().to_string();
    let e = lockdown::end(&r.net, &Who::owner()).await.unwrap();
    assert!(e.ok && e.removed == 1, "{}", e.text);
    let deletes: Vec<_> = r.fake.writes().into_iter().filter(|w| w.method == "DELETE").collect();
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0].path, format!("/ip/firewall/address-list/{mine}"), "exactly that id");
    assert_eq!(entries(&r).iter().map(|e| e[".id"].as_str().unwrap().to_string()).collect::<Vec<_>>(), vec![other], "the hand-made entry stays");
    assert!(lockdown::end(&r.net, &Who::owner()).await.is_err(), "nothing of KAgent's is on any more");
    let written = r.written();
    for want in ["network_lockdown", "\"action\":\"lockdown\"", "network_lockdown_end", "\"action\":\"lockdown end\""] {
        assert!(written.contains(want), "journal and audit both ways: {want} in {written}");
    }
}

#[tokio::test]
async fn a_put_that_timed_out_after_it_was_applied_is_recorded_once() {
    let r = rig(true).await;
    with_rule(&r);
    r.fake.state.lock().unwrap().apply_then_fail = Some(504);
    let d = lockdown::start(&r.net, None, &Who::owner()).await.unwrap();
    assert!(d.ok && d.text.contains("router lockdown 0.0.0.0/0 for 10m"), "{}", d.text);
    r.fake.state.lock().unwrap().apply_then_fail = None;
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err().contains("already on"));
    assert_eq!(entries(&r).len(), 1, "never twice");
    assert_eq!(r.net.guard.registry.as_ref().unwrap().counts(chrono::Utc::now().timestamp()).active, 1);
}

#[tokio::test]
async fn after_a_restart_the_remaining_time_is_read_from_the_router() {
    let r = rig(true).await;
    with_rule(&r);
    let d = lockdown::start(&r.net, Some(10), &Who::owner()).await.unwrap();
    // The router counts down: its entry says 7m30s left.
    for e in r.fake.state.lock().unwrap().lists.iter_mut() {
        e["timeout"] = json!("7m30s");
    }
    let (events, _) = tokio::sync::broadcast::channel(16);
    let alerts = crate::watch::AlertManager::new(r.dir.path().join("alerts2.json"), events, None, false);
    let cfg = RouterConfig { host: r.fake.addr.to_string(), user: "kagent-rw".into(), ..Default::default() };
    let again = Net::new(cfg, r.dir.path(), r.dir.path(), alerts);
    again.set_blocking(BlockingConfig { enabled: true, ..Default::default() });
    again.router.test_plain_http.store(true, std::sync::atomic::Ordering::SeqCst);
    let s = lockdown::status(&again).await;
    assert_eq!((s["active"].as_bool(), s["secondsLeft"].as_u64(), s["madeByKAgent"].as_bool(), s["rule"].as_bool()), (Some(true), Some(450), Some(true), Some(true)), "{s}");
    assert_eq!(s["blockId"].as_str(), Some(d.block_id.as_str()));
    // A router that does not answer: the registry says it is on, the time left is not known now.
    let down = Net::new(RouterConfig { host: "127.0.0.1:9".into(), user: "kagent-rw".into(), ..Default::default() }, r.dir.path(), r.dir.path(), crate::watch::AlertManager::new(r.dir.path().join("alerts3.json"), tokio::sync::broadcast::channel(4).0, None, false));
    down.router.test_plain_http.store(true, std::sync::atomic::Ordering::SeqCst);
    let s = lockdown::status(&down).await;
    assert_eq!((s["active"].as_bool(), s["routerOk"].as_bool(), s["secondsLeft"].is_null()), (Some(true), Some(false), true), "{s}");
    // The entry ended on the router: the reconcile ends the row, and the leak rule never counted it.
    r.fake.state.lock().unwrap().lists.clear();
    r.net.reconcile().await;
    assert!(lockdown::status(&r.net).await["active"] == json!(false));
    assert!(lockdown::end(&r.net, &Who::owner()).await.is_err());
}

#[tokio::test]
async fn the_caps_hold_for_a_lockdown() {
    let r = rig(true).await;
    with_rule(&r);
    r.net.set_blocking(BlockingConfig { enabled: true, max_entries: 1, ..Default::default() });
    let b = super::actions::block(&r.net, &super::BlockRequest { address: "203.0.113.9".into(), minutes: Some(60), ..Default::default() }, &Who::owner()).await.unwrap();
    assert!(b.ok);
    let why = lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err();
    assert!(why.contains("1"), "over the cap: {why}");
    assert_eq!(entries(&r).len(), 0);
    r.net.set_blocking(BlockingConfig { enabled: true, ..Default::default() });
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap().ok);
    // A record without its registry row and without a caller ends nothing (tests_undo.rs has the owner's undo).
    let (ok, text) = kagent_core::tool::UndoHandler::undo(&*r.net, &json!({"kind": "user", "action": "netguard", "step": "end", "address": "0.0.0.0/0"})).await;
    assert!(!ok, "{text}");
    assert_eq!(entries(&r).len(), 1);
}

#[test]
fn the_allowlist_takes_only_the_lockdowns_one_entry() {
    let ok = |b: Value| allowed_write("PUT", "/ip/firewall/address-list", &b);
    assert!(ok(json!({"list": "kagent-lockdown", "address": "0.0.0.0/0", "timeout": "10m", "comment": "kagent: x"})).is_ok());
    assert!(ok(json!({"list": "kagent-lockdown", "address": "0.0.0.0/0", "timeout": "1h"})).is_ok());
    for bad in [
        json!({"list": "kagent-lockdown", "address": "192.0.2.0/24", "timeout": "10m"}),
        json!({"list": "kagent-lockdown", "address": "0.0.0.0/0", "timeout": "61m"}),
        json!({"list": "kagent-lockdown", "address": "0.0.0.0/0", "timeout": "2h"}),
        json!({"list": "kagent-lockdown", "address": "0.0.0.0/0", "timeout": "4m"}),
        json!({"list": "kagent-lockdown", "address": "0.0.0.0/0", "timeout": "1d"}),
        json!({"list": "kagent-block", "address": "0.0.0.0/0", "timeout": "10m"}),
        json!({"list": "kagent-quarantine", "address": "0.0.0.0/0", "timeout": "10m"}),
    ] {
        assert!(ok(bad.clone()).is_err(), "{bad}");
    }
}

/// Section 22.3: nothing but the owner's route starts a lockdown. No tool of the daemon (so no agent, worker, subagent or voice
/// session) offers one, and the routes refuse an agent token and a run token.
#[tokio::test]
async fn no_tool_and_no_agent_token_can_start_a_lockdown() {
    let dir = tempfile::tempdir().unwrap();
    let contracts = crate::tool_catalog::full_registry(dir.path()).contracts();
    assert!(contracts.len() > 50, "the daemon's whole registry: {}", contracts.len());
    for c in &contracts {
        assert!(!c.name.to_lowercase().replace('_', "").contains("lockdown"), "{} is named like a lockdown", c.name);
        // A tool that changes something must not offer one (`security_report` only reads the kernel's own lockdown mode).
        if !c.read_only {
            let text = format!("{} {}", c.description, c.input_schema).to_lowercase();
            assert!(!text.contains("lockdown") && !text.contains("lock down") && !text.contains("kagent-lockdown"), "{} offers a lockdown", c.name);
        }
    }
    let r = rig(true).await;
    with_rule(&r);
    let owner = "owner-token-0123456789".to_string();
    let app = axum::Router::new().nest("/api", crate::server::guard_api(super::http_owner::routes::<()>(r.net.clone()), Arc::new(owner.clone())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    for token in ["at_agenttoken", "at_runtoken_of_a_worker", "wrong"] {
        for m in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::DELETE] {
            let status = client.request(m.clone(), format!("{base}/api/netguard/lockdown")).bearer_auth(token).json(&json!({"minutes": 10})).send().await.unwrap().status().as_u16();
            assert_eq!(status, if token.starts_with("at_") { 403 } else { 401 }, "{m} with {token}");
        }
    }
    assert!(r.fake.requests().is_empty(), "nothing reached the router");
    // The owner: a dry run writes nothing, the start writes one entry, the status counts down, End now removes it.
    let dry: Value = client.post(format!("{base}/api/netguard/lockdown")).bearer_auth(&owner).json(&json!({"minutes": 20, "dryRun": true})).send().await.unwrap().json().await.unwrap();
    assert_eq!((dry["ok"].as_bool(), dry["timeout"].as_str()), (Some(true), Some("20m")), "{dry}");
    assert!(r.fake.writes().is_empty());
    let bad = client.post(format!("{base}/api/netguard/lockdown")).bearer_auth(&owner).json(&json!({"minutes": "ten"})).send().await.unwrap();
    assert_eq!(bad.status().as_u16(), 400);
    let res = client.post(format!("{base}/api/netguard/lockdown")).bearer_auth(&owner).json(&json!({"minutes": 61})).send().await.unwrap();
    assert_eq!(res.status().as_u16(), 400);
    let on: Value = client.post(format!("{base}/api/netguard/lockdown")).bearer_auth(&owner).json(&json!({})).send().await.unwrap().json().await.unwrap();
    assert_eq!(on["ok"], true, "{on}");
    let s: Value = client.get(format!("{base}/api/netguard/lockdown")).bearer_auth(&owner).send().await.unwrap().json().await.unwrap();
    assert_eq!((s["active"].as_bool(), s["madeByKAgent"].as_bool()), (Some(true), Some(true)), "{s}");
    let end: Value = client.delete(format!("{base}/api/netguard/lockdown")).bearer_auth(&owner).send().await.unwrap().json().await.unwrap();
    assert_eq!(end["removed"], 1, "{end}");
    let none = client.delete(format!("{base}/api/netguard/lockdown")).bearer_auth(&owner).send().await.unwrap();
    assert_eq!(none.status().as_u16(), 400);
    server.abort();
}
