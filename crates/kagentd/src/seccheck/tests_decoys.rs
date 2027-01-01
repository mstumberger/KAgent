//! Decoy paths (security-checks.md section 19.8, Y1 to Y3, Y6 and Y7): made, kept and removed by the owner's click only.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{json, Value};

use super::settings::{Kind, Target};
use super::signs_decoys::{Decoys, ENDINGS, PER_SERVER, RANDOM_LEN, WORDS};
use super::test_rig::{rig, Rig};

/// Whether `p` is a path of Y2: a word of the list, 12 of `a-z0-9`, a fixed ending.
fn is_decoy(p: &str) -> bool {
    let Some(rest) = p.strip_prefix('/') else { return false };
    let Some((word, rest)) = rest.split_once('-') else { return false };
    let Some((random, ending)) = rest.split_at_checked(RANDOM_LEN) else { return false };
    p.len() <= 48
        && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"./-".contains(&b))
        && WORDS.contains(&word)
        && random.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && ENDINGS.contains(&ending)
}

#[test]
fn a_thousand_sets_hold_only_the_alphabet_and_no_two_paths_are_equal() {
    let mut all = HashSet::new();
    for _ in 0..1000 {
        let set = Decoys::generate();
        assert_eq!(set.paths().len(), PER_SERVER);
        for p in set.paths() {
            assert!(is_decoy(p), "{p}");
            all.insert(p.clone());
        }
    }
    assert_eq!(all.len(), 1000 * PER_SERVER);
    assert_eq!(format!("{:?}", Decoys::generate()), "Decoys(4 paths)");
}

#[test]
fn the_lines_for_robots_and_nginx_are_fixed_text_and_the_paths() {
    let set = Decoys::of(vec!["/old-abc123def456/".into(), "/dump-000000000000.sql".into()]);
    assert_eq!(set.robots(), ["User-agent: *", "Disallow: /old-abc123def456/", "Disallow: /dump-000000000000.sql"]);
    assert_eq!(
        set.nginx(),
        [
            "location = /old-abc123def456/ { default_type text/plain; return 403 \"Automated testing of this site is not authorised. Stop.\\n\"; }",
            "location = /dump-000000000000.sql { default_type text/plain; return 403 \"Automated testing of this site is not authorised. Stop.\\n\"; }",
        ]
    );
}

/// A server of the list whose signs are switched on.
fn watched(r: &Rig) -> Target {
    let t = r.sec.add_target(Kind::Server, "web1", Some("My server")).unwrap();
    r.owner_sets(json!({"signs": {"servers": [{"target": t.id}]}}));
    t
}

fn held(r: &Rig, t: &Target) -> Vec<String> {
    r.sec.store.decoys(&t.id).unwrap().paths().to_vec()
}

#[test]
fn only_a_watched_server_gets_decoys_and_new_ones_replace_the_old() {
    let r = rig();
    let (site, _) = r.site("example.org");
    let t = r.sec.add_target(Kind::Server, "web1", None).unwrap();
    assert_eq!(r.sec.make_decoys("t_00000000").unwrap_err().code, "not_found");
    assert_eq!(r.sec.make_decoys(&site.id).unwrap_err().code, "wrong_kind");
    assert_eq!(r.sec.make_decoys(&t.id).unwrap_err().code, "off");
    r.owner_sets(json!({"signs": {"servers": [{"target": t.id}]}}));
    r.sec.make_decoys(&t.id).unwrap();
    let first = held(&r, &t);
    assert_eq!(first.len(), PER_SERVER);
    r.sec.make_decoys(&t.id).unwrap();
    let second = held(&r, &t);
    assert_eq!(second.len(), PER_SERVER);
    assert!(second.iter().all(|p| !first.contains(p)));
    r.sec.remove_decoys(&t.id).unwrap();
    assert!(held(&r, &t).is_empty());
    assert_eq!(r.sec.remove_decoys("t_00000000").unwrap_err().code, "not_found");
}

#[test]
fn switching_the_server_off_or_removing_it_drops_them_and_the_feature_off_keeps_them() {
    let r = rig();
    let t = watched(&r);
    r.sec.make_decoys(&t.id).unwrap();
    let made = held(&r, &t);
    // The whole feature off: kept.
    r.owner_sets(json!({"enabled": false}));
    r.sec.signs_prune();
    assert_eq!(held(&r, &t), made);
    r.owner_sets(json!({"enabled": true}));
    // A change from outside removes nothing, also one that takes the server out.
    r.settings.write().unwrap().patch(json!({"seccheck": {"signs": {"servers": []}}})).unwrap();
    r.sec.signs_prune();
    assert_eq!(held(&r, &t), made);
    r.owner_sets(json!({"signs": {"servers": [{"target": t.id, "behindProxy": true}]}}));
    r.sec.signs_prune();
    assert_eq!(held(&r, &t), made);
    // The owner switches the server's signs off.
    r.owner_sets(json!({"signs": {"servers": []}}));
    r.sec.signs_prune();
    assert!(held(&r, &t).is_empty());
    r.owner_sets(json!({"signs": {"servers": [{"target": t.id}]}}));
    r.sec.make_decoys(&t.id).unwrap();
    r.sec.remove_target(&t.id).unwrap();
    assert!(held(&r, &t).is_empty());
}

/// The routes behind the daemon's own door.
async fn serve(r: &Rig, owner: &str) -> String {
    let api = axum::Router::new().nest("/api", crate::server::guard_api(super::http::routes::<()>(r.sec.clone()), Arc::new(owner.to_string())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api/seccheck", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, api).await });
    base
}

#[tokio::test]
async fn the_owners_page_makes_reads_and_removes_them_and_an_agent_token_gets_403() {
    let r = rig();
    let t = watched(&r);
    let base = serve(&r, "owner-token").await;
    let client = reqwest::Client::new();
    let url = format!("{base}/targets/{}/decoys", t.id);
    let agent = format!("{}{}", "at_", "1".repeat(40));
    for bearer in [None, Some(agent.as_str())] {
        for request in [client.post(&url), client.delete(&url), client.get(&base)] {
            let request = match bearer {
                Some(b) => request.bearer_auth(b),
                None => request,
            };
            let status = request.send().await.unwrap().status().as_u16();
            assert_eq!(status, if bearer.is_some() { 403 } else { 401 });
        }
    }
    assert!(held(&r, &t).is_empty());
    let made: Value = client.post(&url).bearer_auth("owner-token").send().await.unwrap().json().await.unwrap();
    let paths = held(&r, &t);
    assert_eq!(made["decoys"]["paths"], json!(paths));
    let view: Value = client.get(&base).bearer_auth("owner-token").send().await.unwrap().json().await.unwrap();
    assert_eq!((&view["targets"][0]["decoys"]["paths"], view["targets"][0]["decoys"]["robots"].as_array().unwrap().len()), (&json!(paths), 5));
    assert_eq!(client.delete(&url).bearer_auth("owner-token").send().await.unwrap().status().as_u16(), 204);
    let view: Value = client.get(&base).bearer_auth("owner-token").send().await.unwrap().json().await.unwrap();
    assert!(view["targets"][0].get("decoys").is_none());
}

#[tokio::test]
async fn the_tool_has_no_action_for_decoys_and_says_none_of_them() {
    let d = super::tests_tool::desk(true).await;
    let t = watched(&d.r);
    d.r.sec.make_decoys(&t.id).unwrap();
    for input in [json!({"action": "decoys", "target": t.id}), json!({"action": "run", "target": t.id, "check": "decoys"}), json!({"action": "list", "decoys": true})] {
        let (cards, status, text) = d.chat(input.clone()).await;
        assert!(cards.is_empty() && status != kagent_core::protocol::ToolCallStatus::Ok, "{input}: {text}");
    }
    for input in [json!({"action": "list"}), json!({"action": "report"}), json!({"action": "report", "target": t.id})] {
        let (_, _, text) = d.chat(input).await;
        for path in held(&d.r, &t) {
            assert!(!text.contains(path.trim_matches('/')), "{text}");
        }
    }
}
