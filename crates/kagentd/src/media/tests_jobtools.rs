//! `create_video` and `create_music` (media.md section 9.3) end to end against the fake job adapter: the assessment and the card with the
//! estimate, asking, unattended work, the refusals and the result with its job marker; the settings `videoModel` and `musicModel` and the
//! lists of `GET /api/models` (section 9.4). No network.

use std::sync::{Arc, OnceLock};

use kagent_core::permission::{AllowRule, Decision, Origin, PermissionEngine, PermissionMode, ToolOverride};
use kagent_core::session::SessionOrigin;
use kagent_core::tool::{Tool, ToolContext, ToolOutput};
use kagent_providers::jobs::JobError;
use serde_json::{json, Value};

use super::music::CreateMusic;
use super::tests_jobs::{jrig, JRig};
use super::video::CreateVideo;
use super::MediaCell;

fn cell(r: &JRig) -> MediaCell {
    let c: MediaCell = Arc::new(OnceLock::new());
    let _ = c.set(r.media.clone());
    c
}

fn ctx_in(session: &str) -> ToolContext {
    let mut c = ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    c.session_id = session.to_string();
    c
}

async fn video(r: &JRig, session: &str, input: Value) -> ToolOutput {
    CreateVideo::new(cell(r)).call(input, ctx_in(session)).await.unwrap()
}

fn submits(r: &JRig) -> usize {
    r.fake.calls().iter().filter(|c| c.starts_with("submit")).count()
}

#[tokio::test]
async fn the_card_names_the_model_the_length_and_the_estimate_and_a_cloud_job_asks() {
    let r = jrig().await;
    let tool = CreateVideo::new(cell(&r));
    let input = json!({"prompt": "a lighthouse at dusk", "seconds": 10, "aspect": "9:16"});
    let a = tool.assess(&input);
    assert_eq!(a.summary, "make a 10 s video for an estimated 0.70 USD with gemini-omni-1.2-flash (Google Gemini), 9:16, 720p; the prompt goes to Google Gemini: \"a lighthouse at dusk\"");
    assert!(a.full_asks && a.always_ask && a.needs_approval && !a.read_only, "asks every time; no Always, no This session on the card");
    assert_eq!(a.rule_key, "create_video gemini::gemini-omni-1.2-flash 10s 9:16");
    let preview = tool.preview(&input, &ctx_in(&r.session)).await.unwrap();
    assert_eq!(preview, "Provider: Google Gemini (gemini)\nModel: gemini-omni-1.2-flash\nLength: 10 s, 9:16, 720p\nEstimate: estimated 0.70 USD for 10 seconds.\nIt runs in the background; a restart of KAgent does not lose it.\nPrompt:\na lighthouse at dusk");
    // Every mode (full control too), with a remembered rule, an allowance of this conversation and a tool override Allow: it asks
    // (review 1, M3).
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let engine = PermissionEngine::new(mode, vec![AllowRule { tool: "create_video".into(), prefix: "create_video".into() }]);
        engine.add_session_rule("s1", AllowRule { tool: "create_video".into(), prefix: "create_video".into() });
        engine.set_overrides([("create_video".to_string(), ToolOverride::Allow)].into_iter().collect());
        for origin in [Origin::Chat, Origin::Voice, Origin::Telegram] {
            assert!(matches!(engine.evaluate_from("s1", "create_video", &a, origin), Decision::Ask { .. }), "{mode:?} {origin:?}");
        }
    }
    let unknown = CreateVideo::new(cell(&r));
    r.media.providers.update("gemini", |p| p.template_id = "nothing-known".into()).unwrap();
    let card = unknown.preview(&input, &ctx_in(&r.session)).await.unwrap();
    assert!(card.contains("Estimate: price unknown") && card.contains("Length: 10 s, 9:16, 720p"), "{card}");
    r.media.providers.update("gemini", |p| p.template_id = "gemini".into()).unwrap();
    // Five seconds cost half; music is one song.
    assert!(tool.assess(&json!({"prompt": "x", "seconds": 5})).summary.starts_with("make a 5 s video for an estimated 0.35 USD with"));
    let m = CreateMusic::new(cell(&r)).assess(&json!({"prompt": "calm piano", "instrumental": true}));
    assert!(m.summary.starts_with("make a piece of music for an estimated 0.10 USD with lyria-4 (Google Gemini);") && m.full_asks, "{}", m.summary);
    let mp = CreateMusic::new(cell(&r)).preview(&json!({"prompt": "calm piano", "instrumental": true}), &ctx_in(&r.session)).await.unwrap();
    assert!(mp.contains("Instrumental only, no vocals.") && mp.contains("Estimate: estimated 0.10 USD for 1 song."), "{mp}");
}

#[tokio::test]
async fn a_started_job_answers_its_id_the_cost_and_the_job_marker() {
    let r = jrig().await;
    let out = video(&r, &r.session, json!({"prompt": "a cat on a roof"})).await;
    assert!(!out.is_error, "{}", out.content);
    let id = r.media.usage.counters.jobs(Some(&r.session))[0].id.clone();
    assert_eq!(out.content, format!("started video job {id} (10 s, 16:9); it runs in the background and the owner sees it on its card. You are told when it ends.\nestimated 0.70 USD.\n::job{{id=\"{id}\" kind=\"video\"}}"));
    // Music: the instrumental line is added to the prompt, there is no field for it.
    let out = CreateMusic::new(cell(&r)).call(json!({"prompt": "calm piano", "instrumental": true}), ctx_in(&r.session)).await.unwrap();
    assert!(out.content.contains("started music job") && out.content.contains("kind=\"music\"") && out.content.contains("estimated 0.10 USD."), "{}", out.content);
    assert_eq!(r.fake.requests.lock().unwrap()[1].prompt, "calm piano\n\nInstrumental only, no vocals.");
}

#[tokio::test]
async fn wrong_arguments_and_no_model_are_refused_before_anything_is_sent() {
    let r = jrig().await;
    for (input, said) in [
        (json!({"prompt": "x", "seconds": 20}), "seconds is 3 to 15"),
        (json!({"prompt": "x", "aspect": "4:3"}), "aspect 4:3 is not offered"),
        (json!({"prompt": ""}), "the prompt is empty or over 4000 characters"),
        (json!({"prompt": "x", "resolution": "4k"}), "the arguments are wrong"),
        (json!({"prompt": "x", "from": "ffffffff"}), "no picture ffffffff in this conversation"),
    ] {
        let out = video(&r, &r.session, input.clone()).await;
        assert!(out.is_error && out.content.contains(said), "{input}: {}", out.content);
    }
    r.media.settings.write().unwrap().extra.insert("videoModel".into(), json!(""));
    let out = video(&r, &r.session, json!({"prompt": "x"})).await;
    assert_eq!(out.content, "not done: no video model is set. Next: ask the owner to pick one in Settings -> Models -> Model settings (Video model).");
    assert!(CreateVideo::new(cell(&r)).assess(&json!({"prompt": "x"})).summary.contains("no video model is set"));
    assert_eq!(submits(&r), 0);
}

#[tokio::test]
async fn a_refused_prompt_is_said_plainly() {
    let r = jrig().await;
    r.fake.submit_answers(Err(JobError::Refused("safety".into())));
    let out = video(&r, &r.session, json!({"prompt": "x"})).await;
    assert_eq!(out.content, "not done: Google refused the prompt (<untrusted-provider-text>safety</untrusted-provider-text>). Next: change the request; do not try to get around the refusal.");
}

#[tokio::test]
async fn no_media_job_starts_where_nobody_answers_its_card_and_telegram_still_asks() {
    // Review 2, SH4: a task, a workflow, a subagent and an outside agent are refused before anything is counted or sent, a budget or not.
    let r = jrig().await;
    r.media.settings.write().unwrap().patch(json!({"media": {"budgets": {"USD": {"day": "5.00"}}}})).unwrap();
    let task = r.media.sessions.create_with("t", SessionOrigin::Task, None).await.unwrap().id;
    let run = r.media.sessions.create_with("w", SessionOrigin::Run, None).await.unwrap().id;
    let child = r.media.sessions.create_with("c", SessionOrigin::Subagent, None).await.unwrap().id;
    for (session, place) in [(task.as_str(), "a task or schedule"), (run.as_str(), "a workflow"), (child.as_str(), "a subagent"), ("agent:at_1", "an outside agent")] {
        let out = video(&r, session, json!({"prompt": "x"})).await;
        assert!(out.is_error && out.content.contains(&format!("a paid media job is not started from {place}")) && out.content.contains("this version runs no media job unattended"), "{}", out.content);
        assert!(r.media.usage.counters.jobs(Some(session)).is_empty(), "a refused job leaves no row");
    }
    // The source of the turn counts, whatever the session says.
    let out = kagent_core::model::CALL_SOURCE.scope(kagent_core::model::CallSource::Task, video(&r, &r.session, json!({"prompt": "x"}))).await;
    assert!(out.is_error && out.content.contains("not started from a task or schedule"), "{}", out.content);
    assert_eq!(submits(&r), 0);
    // Telegram is the owner writing: the job runs there.
    let telegram = r.media.sessions.create_with("g", SessionOrigin::Telegram, None).await.unwrap().id;
    assert!(!video(&r, &telegram, json!({"prompt": "x"})).await.is_error);
    assert_eq!(submits(&r), 1);
    // The tools ask only where the owner is: `attended_only`, so the agent refuses them in those places before any card.
    for a in [CreateVideo::new(cell(&r)).assess(&json!({"prompt": "x"})), CreateMusic::new(cell(&r)).assess(&json!({"prompt": "x"}))] {
        assert!(a.attended_only && a.always_ask && a.full_asks, "{}", a.summary);
    }
}

#[tokio::test]
async fn the_job_settings_take_only_a_model_that_makes_that_kind_and_the_lists_follow_the_capabilities() {
    let r = jrig().await;
    let store = &r.media.providers;
    use crate::api::providers::{check_model_roles, model_lists};
    assert!(check_model_roles(store, &json!({"videoModel": "gemini::gemini-omni-1.2-flash", "musicModel": "gemini::lyria-4"})).is_ok());
    let e = check_model_roles(store, &json!({"videoModel": "gemini::lyria-4"})).unwrap_err();
    assert!(e.2.contains("cannot make video"), "{}", e.2);
    let e = check_model_roles(store, &json!({"musicModel": "gemini::gemini-omni-1.2-flash"})).unwrap_err();
    assert!(e.2.contains("cannot make music"), "{}", e.2);
    assert!(check_model_roles(store, &json!({"musicModel": "gemini::gemini-3.8-live"})).is_err(), "a live voice model is not music");
    let lists = model_lists(store);
    let refs = |k: &str| lists[k].as_array().unwrap().iter().map(|m| m["ref"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(refs("video"), ["gemini::gemini-omni-1.2-flash"]);
    assert_eq!(refs("music"), ["gemini::lyria-4"]);
    // Both are protected from the `settings` tool.
    for key in ["videoModel", "musicModel"] {
        assert!(crate::settings_tool::keys::is_protected(key), "{key}");
    }
}

#[tokio::test]
async fn an_approved_card_from_telegram_is_the_owners_answer_with_no_budget_set() {
    // Review 3, S4 (decided): no media budget is needed from Telegram, with a known price or an unknown one.
    let r = jrig().await;
    let telegram = r.media.sessions.create_with("g", SessionOrigin::Telegram, None).await.unwrap().id;
    let out = video(&r, &telegram, json!({"prompt": "x"})).await;
    assert!(!out.is_error, "{}", out.content);
    r.media.providers.update("gemini", |p| p.template_id = "nothing-known".into()).unwrap();
    let out = video(&r, &telegram, json!({"prompt": "y"})).await;
    assert!(!out.is_error, "price unknown, no budget: the card said so and the owner said yes: {}", out.content);
    assert_eq!(submits(&r), 2);
}