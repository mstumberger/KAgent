//! The pins on the run's JSON and the re-run's refusals (workflows.md section 28): the recorded prompts stay out of the run's JSON, a run
//! without pins says so, and a run whose pinned things are gone says which. The engine's own behaviour is `tests/workflow/pins.rs` of the core.

use kagent_core::agent::children::Profile;
use kagent_core::workflow::pins::{hash_of, models_of, PinnedProfile, Pins, PINS_VERSION};
use kagent_core::workflow::RunState;
use serde_json::Value;

use super::pins::{pins_json, rerun_view};
use super::tests::{engine, sample};

fn pinned_sample(project: &str, prompt: &str) -> kagent_core::workflow::Run {
    let mut run = sample(project, RunState::Done, vec![]);
    let profile = Profile { name: "implementer".into(), description: "d".into(), model: "p::m".into(), tool_groups: vec![], max_iterations: 5, prompt: prompt.into(), read_only: false, output: None };
    run.pins = Some(Pins {
        version: PINS_VERSION,
        engine: "9.9.9".into(),
        definition_hash: hash_of(&run.definition),
        checks_hash: hash_of(&run.definition.checks),
        profiles: vec![PinnedProfile::of_subagent("implementer", Some(&profile))],
        models: models_of(&run.definition, &|_| "p::m".into()),
        rerun_of: None,
        mac: String::new(),
    });
    run
}

/// The pins signed with the key the rig's daemon made (`runs.secret` beside its workflows folder), as the daemon signs a run it starts.
fn signed(mut run: kagent_core::workflow::Run, dir: &std::path::Path) -> kagent_core::workflow::Run {
    let key = std::fs::read_to_string(dir.join("runs.secret")).unwrap();
    let who = kagent_core::workflow::pins::Signed { id: &run.id, workflow: &run.workflow, project: &run.project, goal: &run.goal };
    let mut pins = run.pins.clone().unwrap();
    pins.sign(key.trim().as_bytes(), &who);
    run.pins = Some(pins);
    run
}

#[test]
fn the_runs_json_shows_the_pins_without_the_recorded_prompt() {
    let run = pinned_sample("/p", "THE OWNERS OWN PROMPT TEXT");
    let v = pins_json(&run);
    let text = v.to_string();
    assert!(!text.contains("THE OWNERS OWN PROMPT TEXT"), "{text}");
    assert_eq!(v["definitionShort"].as_str().unwrap().len(), 12);
    assert_eq!(v["profiles"][0]["promptChars"], 26);
    assert_eq!(v["profiles"][0]["recorded"], true);
    assert_eq!(v["engine"], "9.9.9");
    // A run of before the pins: null.
    let mut old = run.clone();
    old.pins = None;
    assert_eq!(pins_json(&old), Value::Null);
    // The full JSON of the run keeps the prompt only in the stored file, never in what the route builds.
    let full = super::http::run_json(&run);
    assert!(!full.to_string().contains("THE OWNERS OWN PROMPT TEXT"), "the run's JSON is made with pins_json");
}

#[test]
fn a_prompt_with_a_secret_is_not_in_the_pins_at_all() {
    let run = pinned_sample("/p", "call it with sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789ABCDEF please");
    let stored = serde_json::to_string(&run).unwrap();
    assert!(!stored.contains("sk-ant-api03"), "the file that is written has no secret from a prompt");
    let v = pins_json(&run);
    assert_eq!(v["profiles"][0]["recorded"], false);
    assert!(v["profiles"][0]["withheld"].as_str().unwrap().contains("only its hash is recorded"));
}

#[tokio::test]
async fn the_button_is_off_with_the_reason_for_a_run_without_pins_and_for_what_is_gone() {
    let (engine, dir) = engine().await;
    let mut run = pinned_sample("/p", "x");
    run.pins = None;
    let v = rerun_view(&engine, &run);
    assert_eq!((v["ok"].as_bool(), v["pinned"].as_bool()), (Some(false), Some(false)));
    assert!(v["why"].as_str().unwrap().contains("before runs recorded their pins"), "{v}");
    // With pins but a project folder that does not exist: named.
    let run = signed(pinned_sample("/no/such/folder/anywhere", "x"), dir.path());
    let v = rerun_view(&engine, &run);
    assert_eq!(v["ok"], false);
    assert!(v["why"].as_str().unwrap().contains("/no/such/folder/anywhere") && v["why"].as_str().unwrap().contains("no longer exists"), "{v}");
    // A folder that exists but a recorded profile that was edited by hand is refused.
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let mut run = pinned_sample(&project.to_string_lossy(), "x");
    run.pins.as_mut().unwrap().profiles[0].subagent.as_mut().unwrap().prompt.push_str(" more");
    let v = rerun_view(&engine, &signed(run.clone(), dir.path()));
    assert!(v["why"].as_str().unwrap().contains("does not match its hash"), "{v}");
    // The same, signed by nobody: the signature is what is named first.
    let v = rerun_view(&engine, &run);
    assert!(v["why"].as_str().unwrap().contains("not signed"), "{v}");
}
