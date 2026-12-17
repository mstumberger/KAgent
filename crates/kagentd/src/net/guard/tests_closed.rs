//! One block at a time, and the checks fail closed (network-guard.md section 5.1, review fix B). Each fails on the code before it:
//! the caps raced with the insert, empty or odd router answers gave empty facts, a PUT that failed after applying was lost.

use serde_json::json;

use super::tests::rig;

#[tokio::test]
async fn six_blocks_at_once_with_a_limit_of_five_let_exactly_five_through() {
    let r = rig(true).await;
    let calls = (1..=6).map(|i| r.call("router_block_ip", json!({"address": format!("203.0.113.{i}")})));
    let outs = futures::future::join_all(calls).await;
    assert_eq!(outs.iter().filter(|o| !o.is_error).count(), 5, "{:?}", outs.iter().map(|o| &o.content).collect::<Vec<_>>());
    assert_eq!(r.fake.writes().len(), 5);
    let r = rig(true).await;
    let same = futures::future::join_all((0..2).map(|_| r.call("router_block_ip", json!({"address": "203.0.113.9"})))).await;
    assert_eq!(same.iter().filter(|o| !o.is_error).count(), 1);
    assert!(same.iter().any(|o| o.content.contains("already blocked")));
    assert_eq!(r.fake.writes().len(), 1);
}

#[tokio::test]
async fn odd_router_answers_refuse_the_block() {
    for (path, value) in [("/ip/address", json!([])), ("/ip/address", json!({})), ("/ip/route", json!(null)), ("/ip/dns", json!([]))] {
        let r = rig(true).await;
        r.fake.state.lock().unwrap().fixtures.insert(path.into(), value.clone());
        let out = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
        assert!(out.is_error && out.content.contains("never-block check cannot run"), "{path} {value}: {}", out.content);
        assert!(r.fake.writes().is_empty());
    }
    // A 200 whose body is not JSON is an error, not "nothing".
    let r = rig(true).await;
    r.fake.state.lock().unwrap().raw.insert("/ip/address".into(), "<html>login</html>".into());
    let out = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    assert!(out.is_error && out.content.contains("not JSON"), "{}", out.content);
    assert!(r.fake.writes().is_empty());
}

#[tokio::test]
async fn the_doh_server_is_never_blocked_and_an_unknown_one_refuses() {
    let r = rig(true).await;
    r.fake.state.lock().unwrap().fixtures.insert("/ip/dns".into(), json!({"servers": "203.0.113.53", "use-doh-server": "https://dns.example/dns-query"}));
    let out = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    assert!(out.is_error && out.content.contains("not in the router's DNS cache"), "{}", out.content);
    r.fake.state.lock().unwrap().fixtures.insert("/ip/dns/cache".into(), json!([{"name": "dns.example", "type": "A", "data": "203.0.113.71"}]));
    let out = r.call("router_block_ip", json!({"address": "203.0.113.71"})).await;
    assert!(out.is_error && out.content.contains("DNS over HTTPS"), "{}", out.content);
    assert!(r.fake.writes().is_empty());
    let ok = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    assert!(!ok.is_error, "{}", ok.content);
}

#[tokio::test]
async fn ipv6_and_a_number_as_timeout_are_refused() {
    let r = rig(true).await;
    let out = r.call("router_block_ip", json!({"address": "2001:db8::9"})).await;
    assert!(out.is_error && out.content.contains("IPv6"), "{}", out.content);
    for t in [json!(0), json!(90), json!(true), json!(["1h"])] {
        let out = r.call("router_block_ip", json!({"address": "203.0.113.9", "timeout": t})).await;
        assert!(out.is_error && out.content.contains("timeout must be text"), "{t}: {}", out.content);
    }
    assert!(r.fake.requests().is_empty());
}

#[tokio::test]
async fn a_put_that_failed_after_applying_is_recorded_and_failures_count_toward_the_rate() {
    let r = rig(true).await;
    r.fake.state.lock().unwrap().apply_then_fail = Some(500);
    let out = r.call("router_block_ip", json!({"address": "203.0.113.9"})).await;
    assert!(!out.is_error && out.content.contains("done"), "{}", out.content);
    let id = r.fake.state.lock().unwrap().lists[0][".id"].as_str().unwrap().to_string();
    let reg = r.net.guard.registry.as_ref().unwrap();
    assert!(reg.active_block(&id, "203.0.113.9", chrono::Utc::now().timestamp()).is_some(), "the entry on the router is KAgent's");
    // Failed attempts count toward the rate limit.
    let r = rig(true).await;
    r.fake.state.lock().unwrap().fail_put = Some((500, json!({"error": 500, "message": "busy"})));
    for i in 1..=5 {
        let out = r.call("router_block_ip", json!({"address": format!("203.0.113.{i}")})).await;
        assert!(out.is_error && out.content.contains("FAILED"), "{}", out.content);
    }
    let sixth = r.call("router_block_ip", json!({"address": "203.0.113.6"})).await;
    assert!(sixth.is_error && sixth.content.contains("5 blocks in the last minute"), "{}", sixth.content);
    assert_eq!(r.net.guard.registry.as_ref().unwrap().counts(chrono::Utc::now().timestamp()).active, 0);
}
