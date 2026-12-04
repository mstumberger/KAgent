//! OpenRouter's key answer and its error bodies as limits (usage.md sections 15.3 and 15.4).
//! FIXTURES: from documentation (limits page, 2026-12-04), not recorded. The page gives an abridged example and the field names;
//! everything else here is built from those field names and written for the test.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::openrouter::{limit_source, limits_from_error, map};
use crate::usage::{limits_of_response, Headers, Level, Limit, Scope, Unit};

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-04T09:30:00Z").unwrap().with_timezone(&Utc)
}

/// The example of the page, abridged, as the page prints it (`remaining` is absent from `free_model_daily_requests`).
fn documented() -> Value {
    json!({"data": {"label": "...6ed", "limit": 500, "limit_reset": "weekly", "limit_remaining": 406.54343450199997, "usage": 420.006262049,
        "usage_daily": 93.456565498, "usage_monthly": 420.006262049, "byok_usage": 0, "is_free_tier": false,
        "free_model_daily_requests": {"used": 1004, "limit": 1000},
        "is_management_key": false, "expires_at": null, "creator_user_id": "u", "allowed_data_regions": ["eu"], "some_new_field": {"x": 1}}})
}

fn of(q: &super::Quota, id: &str) -> Limit {
    q.limits.iter().find(|l| l.id == id).cloned().unwrap_or_else(|| panic!("no limit {id} in {:?}", q.limits))
}

fn with(patch: Value) -> Value {
    let mut v = documented();
    for (k, x) in patch.as_object().unwrap() {
        v["data"][k] = x.clone();
    }
    v
}

#[test]
fn the_documented_example_gives_a_credit_free_requests_and_information() {
    let q = map(&documented(), now()).unwrap();
    let credit = of(&q, "credit");
    assert_eq!((credit.unit, credit.used, credit.total, credit.level, credit.scope), (Unit::Credits, Some(9346), Some(50000), Level::Fine, None), "500 credits, 406.54 left: 93.46 used");
    assert_eq!(credit.note.as_deref(), Some("resets weekly"));
    assert!(credit.resets_at.is_none(), "the page does not say when a week ends: no time is invented");
    let free = of(&q, "free-requests");
    assert_eq!((free.unit, free.used, free.total, free.level, free.scope), (Unit::Requests, Some(1000), Some(1000), Level::Out, Some(Scope::FreeModels)), "used 1004 of 1000: out, the remainder is 0 and never negative");
    assert_eq!(free.resets_at.as_deref(), Some("2026-12-05T00:00:00Z"), "the UTC day ends at midnight UTC");
    let usage = q.usage.unwrap();
    assert_eq!((usage.total, usage.today, usage.week, usage.month, usage.byok), (Some(420.006262049), Some(93.456565498), None, Some(420.006262049), Some(0.0)));
    assert!(!q.no_limit && q.refused.is_empty(), "{:?}", q.refused);
    assert!(q.limits.iter().all(|l| l.asked_time() == Some(now())), "each says when it was asked");
}

#[test]
fn free_requests_apply_to_free_models_only() {
    let free = of(&map(&documented(), now()).unwrap(), "free-requests");
    for (model, applies) in [("meta-llama/llama-3.3-70b-instruct:free", true), ("X/Y:FREE", true), ("anthropic/claude-opus-5", false), ("a/b:freedom", false), ("free/model", false), ("a/b:free-trial", false)] {
        assert_eq!(free.applies_to(model), applies, "{model}");
    }
}

#[test]
fn a_remaining_that_is_given_and_tighter_wins_and_a_missing_one_is_computed() {
    let at = |used: u64, limit: u64, remaining: Option<u64>| {
        let mut f = json!({"used": used, "limit": limit});
        if let Some(r) = remaining {
            f["remaining"] = json!(r);
        }
        let l = of(&map(&with(json!({"free_model_daily_requests": f})), now()).unwrap(), "free-requests");
        (l.used.unwrap(), l.total.unwrap(), l.level)
    };
    assert_eq!(at(412, 1000, None), (412, 1000, Level::Fine));
    assert_eq!(at(50, 50, Some(0)), (50, 50, Level::Out));
    assert_eq!(at(10, 50, Some(0)), (50, 50, Level::Out), "the provider says 0 left: out");
    assert_eq!(at(40, 50, Some(30)), (40, 50, Level::Close), "a looser remaining does not hide the use");
    assert_eq!(at(0, 0, None).2, Level::Out, "a limit of nothing is out");
}

#[test]
fn a_key_with_no_cap_is_no_limit_never_zero_and_never_full() {
    for answer in [with(json!({"limit": null, "limit_remaining": null, "free_model_daily_requests": null})), json!({"data": {"limit": null}})] {
        let q = map(&answer, now()).unwrap();
        assert!(q.no_limit && q.limits.iter().all(|l| l.id != "credit"), "{q:?}");
    }
    let absent = map(&json!({"data": {"usage": 1.5}}), now()).unwrap();
    assert!(!absent.no_limit && absent.limits.is_empty(), "no field: nothing is said");
}

#[test]
fn absent_fields_give_nothing_and_a_cap_with_no_remainder_is_refused_not_guessed() {
    let q = map(&json!({"data": {}}), now()).unwrap();
    assert!(q.limits.is_empty() && q.usage.is_none() && q.refused.is_empty());
    let q = map(&json!({"data": {"limit": 10}}), now()).unwrap();
    assert!(q.limits.is_empty() && q.refused.len() == 1 && q.refused[0].contains("limit_remaining"), "{:?}", q.refused);
    assert!(map(&json!({"error": {"code": 401}}), now()).is_err());
    assert!(map(&json!({"data": 3}), now()).is_err());
    assert!(map(&json!([1]), now()).is_err());
}

#[test]
fn hostile_numbers_are_refused_with_a_sentence_and_never_shown() {
    for (patch, field) in [
        (json!({"limit": -5, "limit_remaining": 1}), "limit"),
        (json!({"limit": 10, "limit_remaining": -1}), "limit_remaining"),
        (json!({"limit": 10, "limit_remaining": 11}), "limit_remaining"),
        (json!({"limit": 1e300, "limit_remaining": 1}), "limit"),
        (json!({"limit": "10", "limit_remaining": "5"}), "limit"),
        (json!({"limit": 10, "limit_remaining": {"x": 1}}), "limit_remaining"),
        (json!({"free_model_daily_requests": {"used": -1, "limit": 50}}), "free_model_daily_requests.used"),
        (json!({"free_model_daily_requests": {"used": 1.5, "limit": 50}}), "free_model_daily_requests.used"),
        (json!({"free_model_daily_requests": {"used": 1, "limit": 1e12}}), "free_model_daily_requests.limit"),
        (json!({"effective_budget": {"limit_usd": -1, "spend_usd": 1}}), "effective_budget.limit_usd"),
        (json!({"usage": -1}), "usage"),
        (json!({"usage_daily": 1e40}), "usage_daily"),
    ] {
        let q = map(&with(patch.clone()), now()).unwrap();
        assert!(q.refused.iter().any(|s| s.contains(field) && s.ends_with("not shown")), "{patch}: {:?}", q.refused);
        let shown = serde_json::to_string(&q.limits).unwrap() + &serde_json::to_string(&q.usage).unwrap();
        for bad in [":-", "e+", "e30", "e40", "e12", "NaN", "null,\"total\":null"] {
            assert!(!shown.contains(bad), "{patch}: {shown}");
        }
    }
    // A refused field takes only itself down.
    let q = map(&with(json!({"limit": -5, "limit_remaining": 1})), now()).unwrap();
    assert!(q.limits.iter().all(|l| l.id != "credit") && q.limits.iter().any(|l| l.id == "free-requests"));
}

#[test]
fn a_label_with_markup_is_not_read_and_unknown_reset_words_are_not_shown() {
    let q = map(&with(json!({"label": "<img src=x onerror=alert(1)>", "limit_reset": "<script>x</script>"})), now()).unwrap();
    let all = format!("{q:?}");
    assert!(!all.contains("script") && !all.contains("onerror"), "{all}");
    assert_eq!(of(&q, "credit").note, None);
    for (word, note) in [("daily", "resets daily"), ("monthly", "resets monthly")] {
        assert_eq!(of(&map(&with(json!({"limit_reset": word})), now()).unwrap(), "credit").note.as_deref(), Some(note));
    }
}

#[test]
fn the_effective_budget_in_usd_with_its_reset() {
    let b = |v: Value| {
        let q = map(&with(json!({"effective_budget": v})), now()).unwrap();
        (q.limits.iter().find(|l| l.id == "budget").cloned(), q.refused)
    };
    let (l, _) = b(json!({"scope": "guardrail", "guardrail_id": "g", "limit_usd": 50, "spend_usd": 12.5, "remaining_usd": 37.5, "reset_interval": "monthly", "resets_at": "2026-12-31T23:59:59Z", "include_byok": true}));
    let l = l.unwrap();
    assert_eq!((l.unit, l.used, l.total, l.level, l.resets_at.as_deref()), (Unit::Usd, Some(1250), Some(5000), Level::Fine, Some("2026-12-31T23:59:59Z")));
    assert_eq!(b(json!({"limit_usd": 50, "spend_usd": 50.4})).0.unwrap().level, Level::Out, "overspent: out, the remainder is 0");
    assert_eq!(b(json!({"limit_usd": 50, "spend_usd": 1, "remaining_usd": 0})).0.unwrap().level, Level::Out, "the provider says 0 left");
    assert_eq!(b(json!({"limit_usd": 50, "remaining_usd": 10})).0.unwrap().used, Some(4000), "spend is computed from the remainder");
    let (none, refused) = b(json!({"limit_usd": 50}));
    assert!(none.is_none() && refused.len() == 1);
    let (l, refused) = b(json!({"limit_usd": 50, "spend_usd": 1, "resets_at": "tomorrow-ish"}));
    assert!(l.unwrap().resets_at.is_none() && refused.iter().any(|s| s.contains("resets_at")));
    assert!(b(Value::Null).0.is_none() && b(json!("x")).0.is_none());
}

#[test]
fn each_documented_limit_source_is_one_sentence_and_an_out_limit() {
    // FIXTURE: the page names the three 402 values and the three 403 values; the rest of the body is written for the test.
    let body = |source: &str| json!({"error": {"code": 402, "message": "Payment Required", "metadata": {"limit_source": source}}}).to_string();
    for (status, source, id, word) in [
        (402, "openrouter_in_flight_budget", "in-flight", "running"),
        (402, "openrouter_key_limit", "credit", "this key"),
        (402, "openrouter_credits", "account-credits", "account"),
        (403, "openrouter_guardrail_budget", "guardrail", "guardrail"),
        (403, "openrouter_workspace_budget", "workspace", "workspace"),
        (403, "openrouter_key_limit", "credit", "this key"),
    ] {
        let s = limit_source(status, &body(source)).unwrap_or_else(|| panic!("{source}"));
        assert!(s.id == id && s.sentence.contains(word) && s.sentence.starts_with("OpenRouter: "), "{source}: {s:?}");
        assert!(["out of credit", "out of quota"].iter().any(|k| s.sentence.contains(k)), "{source}: the loop classes it as a quota error");
        let limits = limits_from_error(status, &body(source));
        assert_eq!((limits.len(), limits[0].level, limits[0].used, limits[0].total), (1, Level::Out, None, None));
        assert_eq!(limits_of_response(status, &Headers::new(), &body(source), now()).len(), 1, "the response reader gives it too");
    }
    for (status, text) in [(402, body("something_new")), (402, "not json".to_string()), (402, json!({"error": {"metadata": {}}}).to_string()), (429, body("openrouter_key_limit")), (500, body("openrouter_key_limit"))] {
        assert!(limit_source(status, &text).is_none(), "{status} {text}");
    }
}

// The 429 of OpenRouter itself: FIXTURE from the page: the body, and the three headers without a suffix; the reset is in milliseconds.
const BODY_429: &str = r#"{"error":{"code":429,"message":"Rate limit exceeded","metadata":{"error_type":"rate_limit_exceeded"}}}"#;

fn headers(pairs: &[(&str, &str)]) -> Headers {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn the_429_of_openrouter_reads_its_reset_in_milliseconds() {
    // 2026-12-04T10:00:00Z in milliseconds: read as seconds it would be the year 58000.
    let ms = "1796378400000";
    let h = headers(&[("x-ratelimit-limit", "20"), ("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", ms)]);
    let limits = limits_of_response(429, &h, BODY_429, now());
    let requests = limits.iter().find(|l| l.id == "requests").expect("the unsuffixed headers are a limit");
    assert_eq!((requests.used, requests.total, requests.level), (Some(20), Some(20), Level::Out));
    assert_eq!(requests.resets_at.as_deref(), Some("2026-12-04T10:00:00Z"));
    let rate = limits.iter().find(|l| l.id == "rate").unwrap();
    assert_eq!(rate.resets_at.as_deref(), Some("2026-12-04T10:00:00Z"), "the 429 limit takes its reset from the header when there is no retry-after");
    assert!(limits.iter().all(|l| l.resets().unwrap().timestamp() < 4_000_000_000), "no year 50000");
    // In seconds since the epoch the same moment is read the same.
    let h = headers(&[("x-ratelimit-limit", "20"), ("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1796378400")]);
    assert_eq!(limits_of_response(429, &h, BODY_429, now())[0].resets_at.as_deref(), Some("2026-12-04T10:00:00Z"));
    // A retry-after wins for the `rate` limit; a header that cannot be read drops its family and invents nothing.
    let h = headers(&[("retry-after", "30"), ("x-ratelimit-reset", ms)]);
    assert_eq!(limits_of_response(429, &h, BODY_429, now()).iter().find(|l| l.id == "rate").unwrap().resets_at.as_deref(), Some("2026-12-04T09:30:30Z"));
    let h = headers(&[("x-ratelimit-limit", "20"), ("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "soon")]);
    assert!(limits_of_response(200, &h, "", now()).is_empty());
}

#[test]
fn the_suffixed_families_win_over_the_unsuffixed() {
    let h = headers(&[("x-ratelimit-limit-requests", "100"), ("x-ratelimit-remaining-requests", "99"), ("x-ratelimit-limit", "20"), ("x-ratelimit-remaining", "0")]);
    let limits = limits_of_response(200, &h, "", now());
    assert_eq!(limits.len(), 1);
    assert_eq!(limits[0].total, Some(100));
}
