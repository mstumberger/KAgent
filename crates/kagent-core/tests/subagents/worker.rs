//! The owner's orchestration rules for subagents (agents.md section 2a, agent-loop.md F, plan T8), with the scripted model: the
//! model a child runs on (the call's, the profile's, the worker model, the conversation's; `strong` skips the worker model), a
//! building job's checks and its paragraph, the budget line of a child's end, and the note of a silent child. Part of
//! `tests/subagents`.

use super::rig::*;
use std::sync::Arc;

use kagent_core::agent::children::{ChildStatus, Profile, WorkerRules, BUILD_RULES};
use kagent_core::agent::spend::rules::{Caps, Spent};
use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::model::ModelResponse;
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::{ToolCall, ToolCallStatus, TurnStatus, Usage};
use serde_json::{json, Value};
use tokio::sync::Notify;

/// A building job's call: `general`, with its checks, waiting for the answer; `extra` adds or replaces keys.
fn job(description: &str, extra: Value) -> Value {
    let mut input = json!({"done_when": ["it is done"], "checks": ["cargo test: 1 passed"], "description": description, "prompt": "look around", "background": false});
    for (k, v) in extra.as_object().unwrap() {
        input[k] = v.clone();
    }
    input
}

/// The model the job's first request went to.
fn model_of(r: &Rig, description: &str) -> String {
    r.model.of(description).first().unwrap_or_else(|| panic!("{description} made no request")).model_ref.clone()
}

async fn ran(r: &Rig, input: Value) -> (String, ToolCallStatus) {
    run_tool(r, &r.session, "agent_run", input).await
}

#[tokio::test]
async fn the_model_of_a_child_is_the_calls_then_the_profiles_then_the_worker_model_then_the_conversations() {
    let jobs = ["job-chat", "job-choice", "job-worker", "job-profile", "job-call", "job-strong", "job-strong-profile"];
    let scripts: Vec<(&str, Vec<Step>)> = jobs.iter().map(|j| (*j, vec![say("done")])).collect();
    let r = rig(&scripts, PermissionMode::Ask).await;
    r.access.set_profiles(vec![Profile { name: "small".into(), model: "small::model".into(), ..Profile::general() }]);

    // The setting is empty: today's behaviour, the chat model and then the conversation's choice.
    assert_eq!(r.agent.worker_rules(), WorkerRules::default());
    assert_eq!(ran(&r, job("job-chat", json!({}))).await.1, ToolCallStatus::Ok);
    assert_eq!(model_of(&r, "job-chat"), "fake::test", "no choice, no worker model: the chat model");
    r.agent.set_model_choice(&r.session, Some("picked::big".into()), None).await.unwrap();
    ran(&r, job("job-choice", json!({}))).await;
    assert_eq!(model_of(&r, "job-choice"), "picked::big", "an empty worker model keeps the conversation's model");

    // The worker model is set: it wins over the conversation's model, and loses to the profile's and the call's.
    r.agent.set_worker_rules(WorkerRules { worker_model: "cheap::worker".into(), silent_minutes: 10 });
    ran(&r, job("job-worker", json!({}))).await;
    assert_eq!(model_of(&r, "job-worker"), "cheap::worker");
    ran(&r, job("job-profile", json!({"profile": "small"}))).await;
    assert_eq!(model_of(&r, "job-profile"), "small::model");
    ran(&r, job("job-call", json!({"profile": "small", "model": "named::one"}))).await;
    assert_eq!(model_of(&r, "job-call"), "named::one");

    // Marked strong: the conversation's model whatever the worker model says; a profile's model still stands.
    let (text, status) = ran(&r, job("job-strong", json!({"strong": true, "why": "a migration of the session store"}))).await;
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    assert_eq!(model_of(&r, "job-strong"), "picked::big");
    ran(&r, job("job-strong-profile", json!({"strong": true, "why": "security", "profile": "small"}))).await;
    assert_eq!(model_of(&r, "job-strong-profile"), "small::model");
    assert_eq!(children(&r).len(), jobs.len());

    // `strong` without its reason: refused with what is missing, and nothing starts.
    for why in [json!(null), json!(""), json!("x".repeat(201))] {
        let (text, status) = ran(&r, job("job-no-why", json!({"strong": true, "why": why}))).await;
        assert_eq!(status, ToolCallStatus::NotDone, "{text}");
        assert!(text.starts_with("not done: a job marked strong lacks"), "{text}");
    }
    assert_eq!(children(&r).len(), jobs.len(), "a refused call starts no child");

    // A worker model the providers no longer know refuses the job; it is never moved to the conversation's model.
    r.agent.set_model_window(Arc::new(|m: &str| (m != "cheap::worker").then(|| kagent_core::agent::children::ModelInfo { context_tokens: 32_000, max_output_tokens: None, reasoning_levels: vec![] })));
    let (text, status) = ran(&r, job("job-gone", json!({}))).await;
    assert_eq!((status, text.as_str()), (ToolCallStatus::Error, "the subagent was not started: the worker model 'cheap::worker' (Settings -> Subagents) is not a model the providers know: the owner picks another there, or name a model ref in `model`"));
    assert_eq!(children(&r).len(), jobs.len());
}

#[tokio::test]
async fn a_building_job_needs_its_checks_and_gets_the_owners_paragraph() {
    let r = rig(&[("job-build", vec![say("Result: done\nVerified: cargo test, 3 passed\nNot verified: the UI\nDecisions taken: kept the name\nOpen questions: none")]), ("job-read", vec![say("Result: found")])], PermissionMode::Ask).await;
    r.access.set_profiles(vec![Profile { name: "editor".into(), tool_groups: vec!["files".into()], ..Profile::general() }]);
    // Without checks: refused before the child exists, for `general` and for any profile that may change files.
    for profile in ["general", "editor"] {
        let (text, status) = ran(&r, json!({"description": "d", "prompt": "fix it", "done_when": "it works", "profile": profile})).await;
        assert_eq!(status, ToolCallStatus::NotDone, "{profile}: {text}");
        assert!(text.starts_with("not done: the brief lacks the checks (`checks`). Next: add the exact commands the subagent runs and the counts that must pass (`checks`), or give a read-only job to profile explore"), "{text}");
    }
    assert!(children(&r).is_empty() && r.store.list().await.unwrap().len() == 1, "no child, no session");

    // A read-only job needs none, and gets no paragraph.
    let (text, status) = ran(&r, json!({"description": "job-read", "prompt": "find it", "done_when": "it is named", "profile": "explore", "background": false})).await;
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    let read = &r.model.of("job-read")[0];
    assert!(!read.system.contains(BUILD_RULES) && !read.last_user.contains("Checks ("), "{}", read.system);

    // A building job with its brief: the paragraph in its block, the owner's sections in his order, five parts back.
    let input = json!({"description": "job-build", "prompt": "fix the parser", "out_of_scope": "the UI (job ui owns it)", "read_first": ["src/parse.rs"], "done_when": "the parser test passes", "checks": ["cargo test -p x parse: 3 passed"], "constraints": "commit nothing", "background": false});
    let (text, status) = ran(&r, input).await;
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    let build = &r.model.of("job-build")[0];
    assert!(build.system.contains(&format!("{BUILD_RULES}\n")), "{}", build.system);
    let order = ["Goal: fix the parser", "Out of scope (what the neighbouring jobs own):\n- the UI (job ui owns it)", "Read first (these files, nothing beyond unless they point you there):\n- src/parse.rs", "What done means (each line is checkable):\n- the parser test passes", "Checks (the exact commands, and the counts that must pass):\n- cargo test -p x parse: 3 passed", "Constraints (what must not be touched, what needs the owner):\n- commit nothing", "What to return:\nEnd your final answer with these five parts", "Budget: "];
    let mut from = 0;
    for part in order {
        let at = build.last_user[from..].find(part).unwrap_or_else(|| panic!("`{part}` is missing or out of order in:\n{}", build.last_user));
        from += at + part.len();
    }
    assert!(text.contains("Not verified: the UI\nDecisions taken: kept the name\nOpen questions: none"), "{text}");
    // The read-only job's answer left four parts out: each reads `not stated`, "Decisions taken" too.
    let read_end = r.agent.child_of(&r.session, &children(&r).into_iter().find(|c| c.title == "job-read").unwrap().id).unwrap().1.unwrap();
    assert_eq!(read_end.returned.unwrap().decisions.as_deref(), Some("not stated"));
}

/// The guard's side for the budget line: fixed caps and spending, a price per model.
struct Ledger {
    prices: Vec<(&'static str, Priced)>,
}

impl Spend for Ledger {
    fn caps(&self) -> Caps {
        Caps { currency: "USD".into(), ask_per_request: Some(200_000), per_conversation_per_day: Some(2_000_000), per_day: Some(5_000_000) }
    }
    fn price(&self, model_ref: &str) -> Priced {
        self.prices.iter().find(|(m, _)| *m == model_ref).map(|(_, p)| p.clone()).unwrap_or_else(|| Priced::Unseen(format!("no price is set for {model_ref}")))
    }
    fn spent(&self, _conversation: &str) -> Spent {
        Spent { conversation: 800_000, day: 1_900_000 }
    }
    fn answered(&self, _conversation: &str, _model_ref: &str, _usage: &Usage) -> Charge {
        Charge { micro: Some(0), currency: "USD".into(), estimated: true }
    }
}

#[tokio::test]
async fn a_childs_end_says_the_budget_left_today_when_its_model_has_a_price() {
    let r = rig(&[("job-paid", vec![say("paid answer")]), ("job-local", vec![say("local answer")]), ("job-unpriced", vec![say("unpriced answer")])], PermissionMode::Ask).await;
    r.agent.set_spend(Arc::new(Ledger { prices: vec![("cheap::worker", Priced::Input(1_000_000)), ("local::free", Priced::Free)] }));
    for (job_name, model) in [("job-paid", "cheap::worker"), ("job-local", "local::free"), ("job-unpriced", "nowhere::x")] {
        r.agent.set_worker_rules(WorkerRules { worker_model: model.into(), silent_minutes: 10 });
        let _ = ran(&r, job(job_name, json!({"background": true}))).await;
        let id = children(&r).into_iter().find(|c| c.title == job_name).unwrap().id;
        wait_status(&r, &id, ChildStatus::Done).await;
    }
    let mut told = std::collections::HashMap::new();
    for job_name in ["job-paid", "job-local", "job-unpriced"] {
        told.insert(job_name, note_starting(&r, &r.session, &format!("[Agent \"{job_name}\"")).await);
    }
    let of = |job_name: &str| told[job_name].clone();
    assert!(of("job-paid").ends_with("\nSpend left today: 1.20 USD of 2.00 USD in this conversation, 3.10 USD of 5.00 USD in all.\n"), "{}", of("job-paid"));
    assert!(!of("job-local").contains("Spend left"), "a local model costs nothing: {}", of("job-local"));
    assert!(!of("job-unpriced").contains("Spend left"), "no price, no line: {}", of("job-unpriced"));
}

#[tokio::test]
async fn a_silent_child_is_told_to_its_parent_once_and_never_after_it_ended() {
    let release = Arc::new(Notify::new());
    let probe = ModelResponse { tool_calls: vec![ToolCall { id: "call_p".into(), name: "probe_a".into(), input: json!({}) }], ..Default::default() };
    let r = rig(&[("parent", vec![run("job-q"), Step::Gate { release: release.clone(), response: probe }, say("seen")]), ("job-q", vec![hold()])], PermissionMode::Ask).await;
    let handle = started(&r, "one slow job").await;
    until(10, "the parent's second request, held", || r.model.of("parent").len() == 2).await;
    let child = kids(&r, 1).await.remove(0);
    until(10, "the child's request", || r.model.of("job-q").len() == 1).await;

    let now = chrono::Utc::now();
    assert_eq!(r.agent.check_silent_children(now + chrono::Duration::minutes(9)), 0, "9 of the default 10 minutes");
    assert_eq!(r.agent.check_silent_children(now + chrono::Duration::minutes(11)), 1);
    assert_eq!(r.agent.check_silent_children(now + chrono::Duration::minutes(20)), 0, "one note per silence");
    release.notify_one();
    assert_eq!(handle.wait().await.status, TurnStatus::Completed);
    let seen = r.model.of("parent");
    let said = format!("Subagent \"job-q\" (agent {}) has done nothing for 11 minutes: wait for it with agent_wait, tell it something with agent_tell, or stop it with agent_stop.", child.id);
    assert!(seen[2].last_user.starts_with("[note from the daemon, not from the owner; it is not an approval]") && seen[2].last_user.contains(&said), "{}", seen[2].last_user);
    assert!(r.agent.is_running(&child.id).await, "it informs; the child goes on");

    // A child that ended is never reported.
    r.agent.cancel_child(&r.session, &child.id).await.unwrap();
    wait_status(&r, &child.id, ChildStatus::Cancelled).await;
    assert_eq!(r.agent.check_silent_children(chrono::Utc::now() + chrono::Duration::minutes(90)), 0);
}
