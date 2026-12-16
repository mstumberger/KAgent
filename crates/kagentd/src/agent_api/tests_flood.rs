//! The flood lock through the real door on a loopback port (agent-integration.md section 3.2): wrong tokens are slowed and then locked
//! while a real token still passes, a token that keeps running into its limit is locked and the owner told once, the owner unlocks it,
//! and the owner's own routes answer at once through all of it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::routing::get;
use axum::Router;
use kagent_core::protocol::AgentEvent;
use reqwest::Method;

use super::flood::{Rules, WRONG};
use super::tests::{rig, Rig, OWNER_TOKEN};

fn small() -> Rules {
    Rules { slow_after: 3, lock_after: 6, window: Duration::from_secs(60), slow_delay: Duration::from_millis(150), first_lock: Duration::from_secs(60), max_lock: Duration::from_secs(600), forget_after: Duration::from_secs(3600), max_counts: 64 }
}

async fn status(r: &Rig, token: &str) -> u16 {
    r.req(Method::GET, "/api/agent/status", token).send().await.unwrap().status().as_u16()
}

/// The lock notices that reached the window, by key.
fn lock_notices(r: &mut Rig) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    while let Ok(ev) = r.events.try_recv() {
        if let AgentEvent::Notice { key: Some(key), text, action, .. } = ev {
            if key.starts_with("agent-lock:") {
                out.push((key, text, action.map(|a| a.path).unwrap_or_default()));
            }
        }
    }
    out
}

/// The owner's side beside the agent door, as `server.rs` mounts them: the API behind the production guard.
async fn owner_side() -> String {
    let api = Router::new().route("/api/state", get(|| async { "state" }));
    let app: Router<()> = crate::server::guard_api(api, Arc::new(OWNER_TOKEN.to_string()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

#[tokio::test]
async fn wrong_tokens_are_slowed_then_locked_and_a_real_token_still_passes() {
    let mut r = rig().await;
    r.api.flood.set_rules(small());
    let real = r.token("claude-code");
    let owner = owner_side().await;
    for _ in 0..3 {
        assert_eq!(status(&r, "at_wrong").await, 401);
    }
    let t = Instant::now();
    assert_eq!(status(&r, "at_wrong").await, 401, "still 401 while slowed");
    assert!(t.elapsed() >= Duration::from_millis(150), "the fourth wrong value waited");
    assert_eq!(status(&r, "").await, 401, "no value counts as wrong too");
    assert_eq!(status(&r, "at_other_wrong").await, 401, "the sixth locks");
    let res = r.req(Method::GET, "/api/agent/status", "at_wrong").send().await.unwrap();
    assert_eq!(res.status(), 429);
    assert!(res.headers().get("retry-after").is_some());
    assert!(res.text().await.unwrap().contains("\"locked\""));
    assert_eq!(status(&r, OWNER_TOKEN).await, 429, "the owner's token is no agent token: at this door it is a wrong value");
    assert_eq!(status(&r, &real).await, 200, "a real agent token is not locked out by somebody's wrong tokens");
    // The owner's own routes are never slowed or locked by it.
    let t = Instant::now();
    let res = r.client.get(format!("{owner}/api/state")).header("authorization", format!("Bearer {OWNER_TOKEN}")).send().await.unwrap();
    assert_eq!(res.text().await.unwrap(), "state");
    assert!(t.elapsed() < Duration::from_millis(150), "answered at once");
    let notices = lock_notices(&mut r);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].1.starts_with("Wrong agent tokens") && notices[0].2 == "/api/agent-tokens/wrong/unlock", "{notices:?}");
    let view = super::owner::view(&r.api);
    assert_eq!(view["locks"][0]["tokenId"], WRONG);
    assert_eq!(view["locks"][0]["reason"], "wrong");
    super::owner::unlock_count(&r.api, WRONG).unwrap();
    assert_eq!(status(&r, "at_wrong").await, 401, "unlocked: a wrong value is a plain 401 again");
}

#[tokio::test]
async fn a_token_that_keeps_running_into_its_limit_is_locked_told_once_and_unlocked_by_the_owner() {
    let mut r = rig().await;
    r.api.flood.set_rules(small());
    let token = r.token("flooder");
    let calm = r.token("calm");
    let id = r.id_of("flooder");
    let owner = owner_side().await;
    let per_minute = r.api.limits.per_minute;
    for _ in 0..per_minute {
        assert_eq!(status(&r, &token).await, 200);
    }
    let mut seen = Vec::new();
    for _ in 0..8 {
        seen.push(status(&r, &token).await);
    }
    assert!(seen.iter().all(|s| *s == 429), "{seen:?}");
    let res = r.req(Method::GET, "/api/agent/status", &token).send().await.unwrap();
    assert!(res.text().await.unwrap().contains("\"locked\""), "locked after six refusals");
    assert_eq!(status(&r, &calm).await, 200, "another token is not touched");
    let ok = r.client.get(format!("{owner}/api/state")).header("authorization", format!("Bearer {OWNER_TOKEN}")).send().await.unwrap();
    assert_eq!(ok.status(), 200, "the owner is never locked out");
    for _ in 0..20 {
        assert_eq!(status(&r, &token).await, 429);
    }
    let notices = lock_notices(&mut r);
    assert_eq!(notices.len(), 1, "told once: {notices:?}");
    assert!(notices[0].1.contains("'flooder'") && notices[0].2 == format!("/api/agent-tokens/{id}/unlock"), "{notices:?}");
    let audit = r.audit_text();
    assert_eq!(audit.matches("\"lock\":true").count(), 1, "one audit record for the lock");
    let refused_lines = audit.lines().filter(|l| l.contains(&id) && l.contains("\"status\":429")).count();
    assert!(refused_lines <= 6, "the requests refused while locked are not written one by one: {refused_lines}");
    let view = super::owner::view(&r.api);
    assert_eq!((view["locks"][0]["tokenId"].as_str(), view["locks"][0]["reason"].as_str(), view["locks"][0]["level"].as_u64()), (Some(id.as_str()), Some("limits"), Some(1)));
    assert!(view["locks"][0]["secs"].as_u64().unwrap() > 50);
    super::owner::unlock_count(&r.api, &id).unwrap();
    assert!(super::owner::unlock_count(&r.api, &id).is_err(), "nothing left to unlock: 404");
    assert!(super::owner::view(&r.api)["locks"].as_array().unwrap().is_empty());
    // Unlocked: the token is back to its plain limit (still past it in this minute, so 429 rate_limited, not locked).
    let res = r.req(Method::GET, "/api/agent/status", &token).send().await.unwrap();
    assert!(res.text().await.unwrap().contains("rate_limited"));
}

#[tokio::test]
async fn revoking_a_locked_token_drops_its_count() {
    let r = rig().await;
    r.api.flood.set_rules(small());
    let _token = r.token("gone");
    let id = r.id_of("gone");
    for _ in 0..6 {
        r.api.flood.strike(&id, "gone", Instant::now());
    }
    assert_eq!(super::owner::view(&r.api)["locks"].as_array().unwrap().len(), 1);
    super::owner::revoke(&r.api, &id).unwrap();
    assert!(super::owner::view(&r.api)["locks"].as_array().unwrap().is_empty());
}
