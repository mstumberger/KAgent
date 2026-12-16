//! The two halves of a lockdown on their own (network-guard.md section 22.4): the headline comes from both entries and both rules, End
//! now and the owner's Undo end both or say which half is still on, an IPv6 entry whose write and lookup both failed is taken over by the
//! reconcile, and the caps count both entries before the first write. Each fails on the code before the second review. Fixtures are from
//! documentation, not recorded.

use std::time::Duration;

use serde_json::{json, Value};

use super::actions::Who;
use super::settings::BlockingConfig;
use super::tests::{rig, Rig};
use super::{lockdown, LOCKDOWN_LIST};
use kagent_core::tool::{ToolContext, UndoHandler};

/// The owner's rules: `Some(true)` enabled, `Some(false)` there but disabled, `None` missing.
fn rules(r: &Rig, v4: Option<bool>, v6: Option<bool>) {
    let rule = |on: Option<bool>| match on {
        Some(on) => json!([{".id": "*9", "chain": "forward", "action": "drop", "comment": "kagent:lockdown", "disabled": if on { "false" } else { "true" }}]),
        None => json!([]),
    };
    let mut s = r.fake.state.lock().unwrap();
    s.fixtures.insert("/ip/firewall/filter".into(), rule(v4));
    s.fixtures.insert("/ipv6/firewall/filter".into(), rule(v6));
}

fn counts(r: &Rig) -> (usize, usize) {
    let s = r.fake.state.lock().unwrap();
    (s.lists.iter().filter(|e| e["list"] == LOCKDOWN_LIST).count(), s.lists6.iter().filter(|e| e["list"] == LOCKDOWN_LIST).count())
}

fn owner() -> ToolContext {
    let mut c = ToolContext::standalone(Duration::from_secs(30), 64 * 1024);
    (c.session_id, c.call_id) = ("ui".into(), "ui_0123456789abcdef".into());
    c
}

#[tokio::test]
async fn the_headline_comes_from_both_halves_and_their_rules() {
    for e4 in [false, true] {
        for e6 in [false, true] {
            for r4 in [Some(true), Some(false), None] {
                for r6 in [Some(true), Some(false), None] {
                    let r = rig(true).await;
                    rules(&r, r4, r6);
                    if e4 {
                        r.fake.add_entry(LOCKDOWN_LIST, "0.0.0.0/0", "kagent: lockdown by the owner");
                    }
                    if e6 {
                        r.fake.add_entry6(LOCKDOWN_LIST, "::/0", "kagent: lockdown by the owner");
                    }
                    let (c4, c6) = (e4 && r4 == Some(true), e6 && r6 == Some(true));
                    let want = match (c4, c6) {
                        (true, true) => "all",
                        (true, false) => "ipv4",
                        (false, true) => "ipv6",
                        (false, false) => "none",
                    };
                    let s = lockdown::status(&r.net).await;
                    let case = format!("entries {e4}/{e6}, rules {r4:?}/{r6:?}: {s}");
                    assert_eq!(s["cut"], want, "{case}");
                    assert_eq!(s["active"], e4 || e6, "{case}");
                    assert_eq!((s["ipv4"]["active"].as_bool(), s["ipv6"]["active"].as_bool()), (Some(e4), Some(e6)), "{case}");
                    assert_eq!((s["ipv4"]["rule"].as_bool(), s["ipv6"]["rule"].as_bool()), (Some(r4 == Some(true)), Some(r6 == Some(true))), "{case}");
                    assert_eq!((s["ipv4"]["cut"].as_bool(), s["ipv6"]["cut"].as_bool()), (Some(c4), Some(c6)), "{case}");
                }
            }
        }
    }
    // The router does not answer: nothing is claimed.
    let r = rig(true).await;
    let cfg = r.net.router.cfg.lock().unwrap().clone();
    r.net.router.set(crate::net::mikrotik::RouterConfig { host: "127.0.0.1:1".into(), ..cfg }, None);
    assert!(lockdown::status(&r.net).await["cut"].is_null());
}

#[tokio::test]
async fn end_now_and_the_owners_undo_end_both_halves_or_say_which_is_still_on() {
    let r = rig(true).await;
    rules(&r, Some(true), Some(true));
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap().ok);
    r.fake.state.lock().unwrap().fail_delete6 = true;
    let e = lockdown::end(&r.net, &Who::owner()).await.unwrap();
    assert!(!e.ok && e.text.contains("STILL ON") && e.text.contains("IPv6"), "{}", e.text);
    assert_eq!(counts(&r), (0, 1));
    let s = lockdown::status(&r.net).await;
    assert_eq!((s["cut"].as_str(), s["active"].as_bool()), (Some("ipv6"), Some(true)), "IPv4 is open again and the card says so: {s}");
    r.fake.state.lock().unwrap().fail_delete6 = false;
    assert!(lockdown::end(&r.net, &Who::owner()).await.unwrap().ok, "End now again removes the half that is left");
    assert_eq!(counts(&r), (0, 0));
    // The owner's Undo of the IPv4 record ends both halves.
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap().ok);
    let journal = r.net.guard.journal().unwrap();
    let records: Vec<Value> = journal.list(50).into_iter().filter(|c| c.tool == "network_lockdown").filter_map(|c| c.undo).collect();
    let v4 = records.iter().find(|u| u["address"] == "0.0.0.0/0").unwrap().clone();
    let o = r.net.undo_from(&v4, &owner()).await;
    let (ok, text) = (o.ok(), o.detail().to_string());
    assert!(ok, "{text}");
    assert_eq!(counts(&r), (0, 0), "{text}");
    // The Undo of the IPv6 record while the IPv4 delete fails: it says IPv4 is still on (a new rig: the caps allow five a minute).
    let r = rig(true).await;
    rules(&r, Some(true), Some(true));
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap().ok);
    let journal = r.net.guard.journal().unwrap();
    let records: Vec<Value> = journal.list(50).into_iter().filter(|c| c.tool == "network_lockdown").filter_map(|c| c.undo).collect();
    let v6 = records.iter().find(|u| u["address"] == "::/0").unwrap().clone();
    r.fake.state.lock().unwrap().fail_delete = true;
    let o = r.net.undo_from(&v6, &owner()).await;
    let (ok, text) = (o.ok(), o.detail().to_string());
    assert!(!ok && text.contains("STILL ON") && text.contains("IPv4"), "{text}");
    assert_eq!(counts(&r), (1, 0));
}

#[tokio::test]
async fn an_ipv6_entry_whose_write_and_lookup_failed_is_taken_over_and_end_now_removes_it() {
    let r = rig(true).await;
    rules(&r, Some(true), Some(true));
    {
        let mut s = r.fake.state.lock().unwrap();
        s.apply_then_fail6 = Some(504);
        s.fail_get6 = true;
    }
    let d = lockdown::start(&r.net, None, &Who::owner()).await.unwrap();
    assert!(d.text.contains("ONLY IPv4"), "{}", d.text);
    assert_eq!(counts(&r), (1, 1), "the router applied it anyway");
    // An entry of someone else in the same list, and one with KAgent's comment beside no failed row of KAgent's, are never taken over.
    let hand = r.fake.add_entry6(LOCKDOWN_LIST, "2001:db8::/32", "made by hand");
    {
        let mut s = r.fake.state.lock().unwrap();
        s.apply_then_fail6 = None;
        s.fail_get6 = false;
    }
    r.net.reconcile().await;
    let s = lockdown::status(&r.net).await;
    assert_eq!((s["cut"].as_str(), s["ipv6"]["madeByKAgent"].as_bool()), (Some("all"), Some(true)), "{s}");
    let e = lockdown::end(&r.net, &Who::owner()).await.unwrap();
    assert_eq!((e.ok, e.removed), (true, 2), "{}", e.text);
    let left: Vec<String> = r.fake.state.lock().unwrap().lists6.iter().map(|e| e[".id"].as_str().unwrap().to_string()).collect();
    assert_eq!(left, vec![hand]);
    r.fake.add_entry6(LOCKDOWN_LIST, "::/0", "kagent: lockdown by the owner");
    r.net.reconcile().await;
    assert_eq!(lockdown::status(&r.net).await["ipv6"]["madeByKAgent"], false, "no failed row of KAgent's: not taken over");
}

#[tokio::test]
async fn the_caps_count_both_entries_before_the_first_write() {
    let r = rig(true).await;
    rules(&r, Some(true), Some(true));
    r.net.set_blocking(BlockingConfig { enabled: true, max_entries: 2, ..Default::default() });
    assert!(super::actions::block(&r.net, &super::BlockRequest { address: "203.0.113.9".into(), minutes: Some(60), ..Default::default() }, &Who::owner()).await.unwrap().ok);
    let writes = r.fake.writes().len();
    let why = lockdown::start(&r.net, None, &Who::owner()).await.unwrap_err();
    assert!(why.contains("cap"), "two entries do not fit beside one: {why}");
    assert_eq!(r.fake.writes().len(), writes, "nothing was written");
    // Without the IPv6 rule one entry is written, and it fits.
    rules(&r, Some(true), None);
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap().ok);
}
