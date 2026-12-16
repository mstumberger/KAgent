//! Pins (workflows.md section 28): a run records what it ran with, and "re-run with the same pins" starts a new run from the record, not
//! from today's files. A second engine over the same folder stands for the daemon of another day, with a profile that was edited.

use std::sync::Arc;

use kagent_core::agent::children::Profile;
use kagent_core::workflow::{Engine, EngineError, RunState};

use super::rig::*;

/// The profile `custom-a` as it is on the first day, and as it is on the second.
fn day_one(name: &str) -> Option<Profile> {
    lookup_profile(name)
}

fn day_two(name: &str) -> Option<Profile> {
    lookup_profile(name).map(|p| if name == "custom-a" { Profile { prompt: "A NEW PROMPT OF TODAY.".into(), model: "ownprov::changed-today".into(), ..p } } else { p })
}

fn engine_with(w: &Wf, lookup: fn(&str) -> Option<Profile>) -> Arc<Engine> {
    let engine = Engine::new(w.agent.clone(), w.dir.path().join("runs"), Arc::new(lookup), definitions(w.defs.clone()));
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    engine.recover();
    engine
}

const DEF: &str = "name: pinned\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: custom-a}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: wrap\n    role: orchestrator\n    do: summary\n";

async fn finished_run(w: &Wf) -> String {
    w.defs.lock().unwrap().insert("pinned".into(), DEF.into());
    w.model.script("Implement T1: build the thing", vec![say("T1 changed")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("pinned", "build the thing").await.id;
    w.until_state(&id, RunState::Done).await;
    id
}

#[tokio::test]
async fn a_run_records_the_hashes_the_profiles_and_the_models_it_started_with() {
    let w = wf().await;
    let id = finished_run(&w).await;
    let run = w.run(&id);
    let pins = run.pins.expect("pins");
    assert_eq!(pins.definition_hash, kagent_core::workflow::pins::hash_of(&run.definition));
    assert_eq!(pins.checks_hash, kagent_core::workflow::pins::hash_of(&run.definition.checks));
    let names: Vec<&str> = pins.profiles.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["custom-a", "reviewer"]);
    let a = &pins.profiles[0];
    assert_eq!(a.model, "ownprov::custom-a-own");
    assert!(a.subagent.as_ref().unwrap().prompt.starts_with("You are the implementer"), "the prompt is recorded");
    assert!(pins.models.iter().any(|m| m.who == "implementer" && m.model == "ownprov::custom-a-own"));
    assert!(pins.rerun_of.is_none());
}

#[tokio::test]
async fn a_rerun_runs_with_the_recorded_prompt_and_model_not_with_todays_profile() {
    let w = wf().await;
    let id = finished_run(&w).await;
    let first = w.model.of("Implement T1: build the thing");
    assert!(first[0].system.contains("You are the implementer") && first[0].model == "ownprov::custom-a-own");
    let today = engine_with(&w, day_two);
    w.model.script("Implement T1: build the thing", vec![say("T1 changed again")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let new = today.rerun(&id, true).await.unwrap();
    assert_ne!(new.id, id);
    assert_eq!(new.pins.as_ref().unwrap().rerun_of.as_deref(), Some(id.as_str()));
    assert_eq!(new.pins.as_ref().unwrap().profiles, w.run(&id).pins.unwrap().profiles, "the same pins");
    until(10, "the rerun is done", || today.get(&new.id).is_some_and(|r| r.state == RunState::Done)).await;
    let seen = w.model.of("Implement T1: build the thing");
    assert_eq!(seen.len(), 2);
    assert!(seen[1].system.contains("You are the implementer") && !seen[1].system.contains("A NEW PROMPT OF TODAY"), "{}", seen[1].system);
    assert_eq!(seen[1].model, "ownprov::custom-a-own", "not today's model");
    // What it takes from the old run: the goal and the project; not its ticket, conversation or schedule.
    let run = today.get(&new.id).unwrap();
    assert_eq!((run.goal.as_str(), run.project.as_str()), (w.run(&id).goal.as_str(), w.run(&id).project.as_str()));
    assert!(run.ticket.is_none() && run.origin_session.is_none() && run.schedule.is_none());
    // The old run is untouched.
    assert_eq!(w.run(&id).state, RunState::Done);
}

#[tokio::test]
async fn something_pinned_that_is_gone_is_named_and_nothing_starts() {
    let w = wf().await;
    let id = finished_run(&w).await;
    // The profile is gone.
    let gone: fn(&str) -> Option<Profile> = |n| if n == "custom-a" { None } else { lookup_profile(n) };
    let today = engine_with(&w, gone);
    let before = today.list(None).len();
    let e = today.rerun(&id, true).await.unwrap_err();
    assert!(matches!(&e, EngineError::Invalid(m) if m.contains("the profile 'custom-a' no longer exists")), "{e}");
    // The folder is gone.
    let moved = w.project.with_file_name("project-moved");
    std::fs::rename(&w.project, &moved).unwrap();
    let e = w.engine.rerun(&id, true).await.unwrap_err();
    assert!(matches!(&e, EngineError::Invalid(m) if m.contains("project folder") && m.contains("no longer exists")), "{e}");
    std::fs::rename(&moved, &w.project).unwrap();
    assert_eq!(today.list(None).len(), before, "no run was made");
    // A model that cannot be used now.
    w.agent.set_usable_models(Arc::new(|m: &str| if m == "ownprov::custom-a-own" { Err("the provider ownprov was removed") } else { Ok(kagent_core::agent::children::ModelInfo { context_tokens: 8192, max_output_tokens: None, reasoning_levels: vec![] }) }));
    let e = w.engine.rerun(&id, true).await.unwrap_err();
    assert!(matches!(&e, EngineError::Invalid(m) if m.contains("ownprov::custom-a-own") && m.contains("cannot be used now") && m.contains("with another model")), "{e}");
    assert_eq!(w.engine.list(None).len(), 1);
}

#[tokio::test]
async fn an_old_run_without_pins_says_so_and_does_not_start() {
    let w = wf().await;
    let id = finished_run(&w).await;
    let path = w.dir.path().join("runs").join(&id).join("run.json");
    let mut json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    json.as_object_mut().unwrap().remove("pins");
    std::fs::write(&path, json.to_string()).unwrap();
    let today = engine_with(&w, day_one);
    assert!(today.get(&id).unwrap().pins.is_none());
    let e = today.rerun(&id, true).await.unwrap_err();
    assert!(matches!(&e, EngineError::Invalid(m) if m.contains("has no recorded pins")), "{e}");
    assert!(matches!(today.rerun("run_nope", true).await.unwrap_err(), EngineError::NotFound(_)));
}
