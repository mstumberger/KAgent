//! Permissions come from today, never from a pin (workflows.md section 28): a pin holds a worker's prompt and its model, and what a worker
//! may do (tool groups, read-only, iterations, the coder's mode, tool and skipping of checks) is the profile as it is when the worker starts.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kagent_core::agent::children::{CoderMode, CoderProfile, CoderTool, Profile};
use kagent_core::workflow::{Engine, RunState, StartRequest};

use super::coder::{profile as coder_profile, Play};
use super::rig::*;

type Today = Arc<Mutex<HashMap<String, Profile>>>;

/// An engine over the folder of `w` whose profiles are `today`'s entries, else the standard ones.
fn engine_over(w: &Wf, today: &Today) -> Arc<Engine> {
    let t = today.clone();
    let engine = Engine::new(w.agent.clone(), w.dir.path().join("runs"), Arc::new(move |n: &str| t.lock().unwrap().get(n).cloned().or_else(|| lookup_profile(n))), definitions(w.defs.clone()));
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    engine.set_pin_key(PIN_KEY.to_vec());
    engine.recover();
    engine
}

fn request(w: &Wf, workflow: &str) -> StartRequest {
    StartRequest { workflow: workflow.into(), project: w.project.to_string_lossy().to_string(), goal: "build the thing".into(), origin_session: None, ticket: None, models: HashMap::new(), schedule: None, attended: true, desk: false, trigger: None, event: None }
}

const DEF: &str = "name: pinned\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: custom-a}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: wrap\n    role: orchestrator\n    do: summary\n";

/// What the owner narrowed: the files group only, read-only, one request, and a prompt and a model of its own.
fn narrowed(name: &str) -> Profile {
    Profile { tool_groups: vec!["files".into()], read_only: true, max_iterations: 1, prompt: "A NEW PROMPT OF TODAY.".into(), model: "ownprov::changed-today".into(), ..lookup_profile(name).unwrap() }
}

#[tokio::test]
async fn a_worker_started_after_the_owner_narrowed_its_profile_has_todays_permissions_and_the_recorded_prompt_and_model() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("pinned".into(), DEF.into());
    let today: Today = Default::default();
    let engine = engine_over(&w, &today);
    let release = Arc::new(tokio::sync::Notify::new());
    // The implementer holds; the owner narrows the profile of the reviewer, which is the run's next worker.
    w.model.script("Implement T1: build the thing", vec![Step::Gate(release.clone(), match say("T1 changed") { Step::Say(r) => r, _ => unreachable!() })]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let run = engine.start_run(request(&w, "pinned")).await.unwrap();
    until(10, "the implementer is asked", || !w.model.of("Implement T1: build the thing").is_empty()).await;
    today.lock().unwrap().insert("reviewer".into(), narrowed("reviewer"));
    release.notify_one();
    until(10, "the run is done", || engine.get(&run.id).is_some_and(|r| r.state == RunState::Done)).await;
    let seen = w.model.of("Review T1: build the thing");
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].tools.iter().any(|t| t == "shell" || t == "probe_c"), "only what the owner left it: {:?}", seen[0].tools);
    assert!(seen[0].system.contains("You are the reviewer") && !seen[0].system.contains("A NEW PROMPT OF TODAY"), "the pinned prompt: {}", seen[0].system);
    assert_ne!(seen[0].model, "ownprov::changed-today", "the pinned model, not today's");
}

#[tokio::test]
async fn a_rerun_after_the_owner_narrowed_a_profile_runs_with_todays_permissions() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("pinned".into(), DEF.into());
    let today: Today = Default::default();
    let engine = engine_over(&w, &today);
    w.model.script("Implement T1: build the thing", vec![say("T1 changed")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let first = engine.start_run(request(&w, "pinned")).await.unwrap();
    until(10, "the first run is done", || engine.get(&first.id).is_some_and(|r| r.state == RunState::Done)).await;
    today.lock().unwrap().insert("custom-a".into(), narrowed("custom-a"));
    w.model.script("Implement T1: build the thing", vec![say("T1 changed again")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let new = engine.rerun(&first.id, true).await.unwrap();
    until(10, "the rerun is done", || engine.get(&new.id).is_some_and(|r| r.state == RunState::Done)).await;
    let seen = w.model.of("Implement T1: build the thing");
    assert_eq!(seen.len(), 2);
    assert!(seen[0].tools.iter().any(|t| t == "shell") && !seen[1].tools.iter().any(|t| t == "shell" || t == "probe_c"), "{:?} then {:?}", seen[0].tools, seen[1].tools);
    assert!(seen[1].system.contains("You are the implementer") && !seen[1].system.contains("A NEW PROMPT OF TODAY"));
    assert_eq!(seen[1].model, "ownprov::custom-a-own");
}

#[tokio::test]
async fn a_profile_that_is_gone_today_stops_the_next_worker_and_names_it() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("pinned".into(), DEF.into());
    let gone: Arc<Mutex<bool>> = Default::default();
    let g = gone.clone();
    let engine = Engine::new(w.agent.clone(), w.dir.path().join("runs"), Arc::new(move |n: &str| if n == "reviewer" && *g.lock().unwrap() { None } else { lookup_profile(n) }), definitions(w.defs.clone()));
    engine.set_pin_key(PIN_KEY.to_vec());
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    let release = Arc::new(tokio::sync::Notify::new());
    w.model.script("Implement T1: build the thing", vec![Step::Gate(release.clone(), match say("T1 changed") { Step::Say(r) => r, _ => unreachable!() })]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let run = engine.start_run(request(&w, "pinned")).await.unwrap();
    until(10, "the implementer is asked", || !w.model.of("Implement T1: build the thing").is_empty()).await;
    *gone.lock().unwrap() = true;
    release.notify_one();
    until(10, "the task says why", || engine.get(&run.id).is_some_and(|r| r.tasks.first().is_some_and(|t| !t.error.is_empty()))).await;
    let t = engine.get(&run.id).unwrap().tasks[0].clone();
    assert!(t.error.contains("reviewer") && t.error.contains("no longer exists"), "{}", t.error);
    assert!(w.model.of("Review T1: build the thing").is_empty(), "no reviewer started with the recorded profile");
}

#[tokio::test]
async fn a_coder_started_after_the_owner_narrowed_its_profile_has_todays_mode_tool_and_checks_and_the_recorded_model() {
    let (w, fake) = super::coder::coded().await;
    *fake.today.lock().unwrap() = Some(vec![CoderProfile { model: "claude-sonnet-pinned".into(), ..coder_profile("claude-edit", CoderMode::Edit) }, coder_profile("claude-plan", CoderMode::Plan)]);
    fake.play(Play::Report(&["a.rs"], "first try"));
    fake.play(Play::Report(&["a.rs"], "second try\nf1: fixed - done"));
    let release = Arc::new(tokio::sync::Notify::new());
    w.model.script("Review T1: build the thing", vec![Step::Gate(release.clone(), match changes("redo it") { Step::Say(r) => r, _ => unreachable!() }), pass()]);
    let run = w.start("coded", "build the thing").await;
    until(10, "the review is asked", || !w.model.of("Review T1: build the thing").is_empty()).await;
    // Today the profile is a planner's, with another tool and another model.
    *fake.today.lock().unwrap() = Some(vec![CoderProfile { model: "claude-opus-today".into(), tool: CoderTool::Codex, ..coder_profile("claude-edit", CoderMode::Plan) }, coder_profile("claude-plan", CoderMode::Plan)]);
    release.notify_one();
    w.until_state(&run.id, RunState::Done).await;
    let started = fake.started.lock().unwrap();
    assert_eq!(started.len(), 2);
    assert_eq!((started[0].profile.mode, started[0].profile.tool, started[0].profile.model.as_str()), (CoderMode::Edit, CoderTool::Claude, "claude-sonnet-pinned"));
    assert_eq!((started[1].profile.mode, started[1].profile.tool), (CoderMode::Plan, CoderTool::Codex), "today's mode and tool");
    assert_eq!(started[1].profile.model, "claude-sonnet-pinned", "the recorded model");
}

#[tokio::test]
async fn a_coder_profile_that_skips_checks_today_is_never_started_from_a_pin_that_did_not() {
    let (w, fake) = super::coder::coded().await;
    fake.play(Play::Report(&["a.rs"], "first try"));
    fake.play(Play::Report(&["a.rs"], "second try"));
    let release = Arc::new(tokio::sync::Notify::new());
    w.model.script("Review T1: build the thing", vec![Step::Gate(release.clone(), match changes("redo it") { Step::Say(r) => r, _ => unreachable!() }), pass()]);
    let run = w.start("coded", "build the thing").await;
    until(10, "the review is asked", || !w.model.of("Review T1: build the thing").is_empty()).await;
    *fake.today.lock().unwrap() = Some(vec![CoderProfile { skip_permissions: true, ..coder_profile("claude-edit", CoderMode::Edit) }, coder_profile("claude-plan", CoderMode::Plan)]);
    release.notify_one();
    until(10, "the second coder is refused", || w.run(&run.id).tasks.iter().any(|t| t.error.contains("skips the tool's own permission checks"))).await;
    assert_eq!(fake.started.lock().unwrap().len(), 1, "the second coder was not started");
}

/// A rule that refuses these model refs in every project.
struct Refuses(Mutex<Vec<String>>);

impl kagent_core::agent::project_rules::ProjectRules for Refuses {
    fn model(&self, _: &str, model_ref: &str) -> Option<String> {
        self.0.lock().unwrap().iter().any(|m| m == model_ref).then(|| format!("not sent: {model_ref} is at Cloud"))
    }
    fn coder(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn restricts(&self, _: &str) -> Option<String> {
        Some("project acme allows only local providers".into())
    }
}

#[tokio::test]
async fn the_project_rule_judges_the_model_a_rerun_will_really_run_not_todays() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("pinned".into(), DEF.into());
    let today: Today = Default::default();
    let engine = engine_over(&w, &today);
    let rule = Arc::new(Refuses(Default::default()));
    w.agent.set_project_rules(rule.clone());
    w.model.script("Implement T1: build the thing", vec![say("T1 changed")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let first = engine.start_run(request(&w, "pinned")).await.unwrap();
    until(10, "the first run is done", || engine.get(&first.id).is_some_and(|r| r.state == RunState::Done)).await;
    // Today's profile names a model the rule refuses; the one the rerun runs with (the recorded one) is fine: the rerun starts.
    today.lock().unwrap().insert("custom-a".into(), narrowed("custom-a"));
    rule.0.lock().unwrap().push("ownprov::changed-today".into());
    w.model.script("Implement T1: build the thing", vec![say("again")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let second = engine.rerun(&first.id, true).await.unwrap();
    until(10, "the rerun is done", || engine.get(&second.id).is_some_and(|r| r.state == RunState::Done)).await;
    // The recorded model is refused now (today's is not): the rerun does not start.
    rule.0.lock().unwrap().clear();
    rule.0.lock().unwrap().push("ownprov::custom-a-own".into());
    let e = engine.rerun(&first.id, true).await.unwrap_err();
    assert!(e.to_string().contains("ownprov::custom-a-own is at Cloud"), "{e}");
}
