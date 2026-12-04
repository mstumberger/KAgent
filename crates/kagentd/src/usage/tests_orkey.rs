//! The OpenRouter key's limits in the hub: scope, out and clearing, staleness, the 402 bodies (usage.md section 15).
//! FIXTURES: from documentation (limits page, 2026-12-04), not recorded.

use chrono::Duration;
use kagent_providers::usage::{limits_of_response, Headers, Observation};
use serde_json::json;

use super::tests_quota::{rig, Rig, KEY};
use crate::routes::Gate;

fn documented() -> String {
    json!({"data": {"label": "...6ed", "limit": 500, "limit_reset": "weekly", "limit_remaining": 406.54343450199997, "usage": 420.006262049,
        "usage_daily": 93.456565498, "usage_monthly": 420.006262049, "byok_usage": 0, "is_free_tier": false,
        "free_model_daily_requests": {"used": 1004, "limit": 1000}}})
    .to_string()
}

fn limit<'a>(row: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    row["limits"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap_or_else(|| panic!("no {id} in {row}"))
}

const FREE: &str = "meta-llama/llama-3.3-70b-instruct:free";
const PAID: &str = "anthropic/claude-opus-5";

fn blocked(r: &Rig, model: &str) -> Option<String> {
    r.hub.blocked("openrouter", model, false, r.hub.now()).map(|b| b.text)
}

#[tokio::test]
async fn the_documented_answer_is_in_the_view_with_the_free_count_apart() {
    let r = rig(&documented()).await;
    r.hub.run_quota("openrouter").await;
    let row = r.row();
    let credit = limit(&row, "credit");
    assert_eq!((credit["unit"].as_str(), credit["used"].as_u64(), credit["total"].as_u64(), credit["level"].as_str(), credit["note"].as_str()), (Some("credits"), Some(9346), Some(50000), Some("fine"), Some("resets weekly")));
    let free = limit(&row, "free-requests");
    assert_eq!((free["scope"].as_str(), free["level"].as_str(), free["used"].as_u64()), (Some("freeModels"), Some("out"), Some(1000)));
    assert_eq!(row["tightest"]["id"], "credit", "the free count does not make the ring of a paid model red");
    assert_eq!(row["quota"]["usage"]["today"], 93.456565498);
    assert_eq!((row["quota"]["noLimit"].as_bool(), row["quota"]["stale"].as_bool(), row["quota"]["askedAt"].as_str()), (Some(false), Some(false), Some("2026-12-04T09:00:00Z")));
    let all = serde_json::to_string(&r.hub.view()).unwrap();
    assert!(!all.contains(KEY) && !all.contains("6ed"), "neither the key nor the label is in the view");
}

#[tokio::test]
async fn used_free_requests_block_free_models_only_and_clear_when_a_later_answer_shows_room() {
    let r = rig(&documented()).await;
    r.hub.run_quota("openrouter").await;
    let text = blocked(&r, FREE).expect("a free model is out");
    assert!(text.contains("Free-model requests today"), "{text}");
    assert_eq!(blocked(&r, PAID), None, "a paid model is not");
    assert_eq!(r.hub.blocked("openrouter", "x/y:FREE", true, r.hub.now()).map(|b| b.state), Some("out"));
    // Later the day has turned: the answer shows room, and the limit goes.
    r.advance(Duration::minutes(10));
    r.say(&json!({"data": {"limit": 500, "limit_remaining": 400, "free_model_daily_requests": {"used": 12, "limit": 1000, "remaining": 988}}}).to_string());
    r.hub.run_quota("openrouter").await;
    assert_eq!(blocked(&r, FREE), None);
    assert_eq!(limit(&r.row(), "free-requests")["level"], "fine");
    // A field that went away removes its limit.
    r.say(&json!({"data": {"limit": null, "limit_remaining": null}}).to_string());
    r.hub.run_quota("openrouter").await;
    let row = r.row();
    assert!(row["limits"].as_array().unwrap().is_empty() && row["tightest"].is_null() && row["quota"]["noLimit"] == true, "{row}");
}

#[tokio::test]
async fn a_spent_credit_is_out_for_every_model_and_the_free_day_ends_at_midnight_utc() {
    let r = rig(&json!({"data": {"limit": 10, "limit_remaining": 0, "free_model_daily_requests": {"used": 50, "limit": 50}}}).to_string()).await;
    r.hub.run_quota("openrouter").await;
    assert!(blocked(&r, PAID).is_some_and(|t| t.contains("Credit on this key")));
    assert!(blocked(&r, FREE).is_some());
    assert_eq!(r.row()["tightest"]["level"], "out");
    // 15 hours later it is 2026-12-05 00:00 UTC or later: the free day is over (until the next answer says so again), the key's cap is not.
    r.advance(Duration::hours(15));
    assert_eq!(blocked(&r, PAID), None, "the credit answer is 15 hours old: stale, not current for out");
    assert!(r.hub.provider_limits_at("openrouter", false, r.hub.now_local()).iter().all(|l| l.id != "free-requests"), "the day's count ended with the day");
}

#[tokio::test]
async fn an_old_answer_is_shown_with_its_age_and_is_never_current_for_out() {
    let r = rig(&json!({"data": {"limit": 10, "limit_remaining": 0}}).to_string()).await;
    r.hub.run_quota("openrouter").await;
    assert!(blocked(&r, PAID).is_some());
    r.advance(Duration::minutes(45));
    assert!(blocked(&r, PAID).is_some(), "45 minutes: still current");
    r.advance(Duration::minutes(1));
    assert_eq!(blocked(&r, PAID), None, "46 minutes: not current, not a reason to skip");
    let row = r.row();
    assert_eq!((limit(&row, "credit")["stale"].as_bool(), row["quota"]["stale"].as_bool(), row["tightest"].is_null()), (Some(true), Some(true), true));
    assert_eq!(limit(&row, "credit")["askedAt"], "2026-12-04T09:00:00Z");
    // Asked again, it is current again.
    r.hub.run_quota("openrouter").await;
    assert!(blocked(&r, PAID).is_some() && r.row()["quota"]["stale"] == false);
}

#[tokio::test]
async fn a_402_names_its_limit_and_the_next_answer_of_the_endpoint_replaces_it() {
    let r = rig(&json!({"data": {"limit": 10, "limit_remaining": 4}}).to_string()).await;
    let body = json!({"error": {"code": 402, "message": "x", "metadata": {"limit_source": "openrouter_key_limit"}}}).to_string();
    let limits = limits_of_response(402, &Headers::new(), &body, r.hub.now());
    r.hub.observe("openrouter", Observation { status: 402, limits, seen: r.hub.now() });
    assert!(blocked(&r, PAID).is_some_and(|t| t.contains("Credit on this key")), "out at once, before any answer of the endpoint");
    r.settled(1).await;
    assert_eq!(blocked(&r, PAID), None, "the answer of the endpoint shows room: out is gone");
    assert_eq!(limit(&r.row(), "credit")["used"], 600);
    // The other sources are limits of their own and end after ten minutes.
    for (source, name) in [("openrouter_credits", "Account credits"), ("openrouter_guardrail_budget", "Guardrail budget")] {
        let body = json!({"error": {"metadata": {"limit_source": source}}}).to_string();
        let status = if source == "openrouter_credits" { 402 } else { 403 };
        r.hub.observe("openrouter", Observation { status, limits: limits_of_response(status, &Headers::new(), &body, r.hub.now()), seen: r.hub.now() });
        assert!(blocked(&r, PAID).is_some_and(|t| t.contains(name)), "{name}");
        r.advance(Duration::minutes(11));
        assert_eq!(blocked(&r, PAID), None, "{name} ends after ten minutes with no reset");
    }
}

#[tokio::test]
async fn a_429_with_a_millisecond_reset_blocks_until_that_time() {
    let r = rig(&documented()).await;
    let h: Headers = [("x-ratelimit-limit", "20"), ("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1796378400000")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let body = r#"{"error":{"code":429,"message":"Rate limit exceeded","metadata":{"error_type":"rate_limit_exceeded"}}}"#;
    r.hub.observe("openrouter", Observation { status: 429, limits: limits_of_response(429, &h, body, r.hub.now()), seen: r.hub.now() });
    let b = r.hub.blocked("openrouter", PAID, false, r.hub.now()).expect("out");
    assert_eq!(b.until.map(|t| t.to_rfc3339()), Some("2026-12-04T10:00:00+00:00".to_string()));
    r.advance(Duration::minutes(61));
    assert_eq!(blocked(&r, PAID), None, "after the reset");
}

#[tokio::test]
async fn hostile_answers_show_a_sentence_and_no_limit() {
    let r = rig(&json!({"data": {"limit": -5, "limit_remaining": 1e300, "usage": -1, "label": "<b>x</b>"}}).to_string()).await;
    r.hub.run_quota("openrouter").await;
    let row = r.row();
    assert!(row["limits"].as_array().unwrap().is_empty());
    assert!(row["quota"]["refused"].as_array().unwrap().len() >= 2, "{}", row["quota"]);
    assert!(row["quota"]["usage"].is_null() && !serde_json::to_string(&row).unwrap().contains("<b>"));
}
