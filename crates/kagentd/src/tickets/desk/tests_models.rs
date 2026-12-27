//! The models of the desk's runs (factory.md sections 5.2 to 5.6) on the fake coder: what the plan run and the build are asked for, what
//! they report, and what is kept and shown. The model names the fake reports are made up.

use std::time::{Duration, Instant};

use kagent_core::workflow::definition::Role;
use kagent_core::workflow::RunState;
use serde_json::json;

use super::go::{Caller, TEAM_WORKFLOW};
use super::settings::Build;
use super::tests::{line, Rig};
use super::tests_go::build_rig;
use super::Phase;
use crate::tickets::Kind;

/// Each run writes the model it was given (`-`: none), then reports `reports` as its model (empty: none), then the plan.
fn tool(r: &Rig, reports: &str, plan: &str) {
    let model = if reports.is_empty() { String::new() } else { line(json!({"k": "model", "v": reports})) };
    r.tool(&format!("echo \"$3 $4\" >> $OUT/models\nif [ \"$3\" = edit ]; then echo built > built.txt; fi\n{model}{}", line(json!({"k": "final", "ok": true, "text": plan}))));
}

fn models(r: &Rig) -> Vec<String> {
    std::fs::read_to_string(r.out("models")).unwrap_or_default().lines().map(str::to_string).collect()
}

/// Wait for the build's run to end (the ticket is `in_review` already after the plan, so its state says nothing).
async fn built(r: &Rig, key: &str) {
    let run = r.desk.entry(key).build_run.unwrap();
    let end = Instant::now() + Duration::from_secs(60);
    while r.desk.engine.get().unwrap().get(&run).unwrap().state != RunState::Done {
        assert!(Instant::now() < end, "{:?}", r.desk.engine.get().unwrap().get(&run));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn the_plan_and_the_build_ask_for_the_models_of_the_settings_and_keep_the_reported_one() {
    let r = build_rig().await;
    tool(&r, "made-up-model-1", "## Plan\n1. Add built.txt.\n");
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    assert_eq!(models(&r), ["plan fable"]);
    assert_eq!((e.plan_model_asked.as_deref(), e.plan_model_used.as_deref()), (Some("fable"), Some("made-up-model-1")));
    let view = r.desk.view(&t.key).unwrap();
    let plan = view.plan_model.unwrap();
    assert!(plan.differs, "{plan:?}");
    assert!(view.build_model.is_none(), "nothing was built yet");
    r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap();
    built(&r, &t.key).await;
    assert_eq!(models(&r), ["plan fable", "edit sonnet"]);
    let view = r.desk.view(&t.key).unwrap();
    let engine = r.desk.engine.get().unwrap();
    let run = engine.get(view.build_run.as_deref().unwrap()).unwrap();
    let worker = run.tasks[0].workers.iter().find(|w| w.role == "implementer").unwrap();
    assert_eq!(worker.model.as_deref(), Some("made-up-model-1"), "the model the run reported is on the run");
    let build = view.build_model.unwrap();
    assert_eq!((build.asked.as_deref(), build.used.as_deref()), (Some("sonnet"), Some("made-up-model-1")));
}

#[tokio::test]
async fn empty_settings_name_no_model_and_a_run_that_reports_none_stays_not_reported() {
    let r = build_rig().await;
    r.settings.write().unwrap().patch(json!({"desk": {"planModel": "", "buildModel": "", "securityBuildModel": ""}})).unwrap();
    tool(&r, "", "## Plan\n1. Add built.txt.\n");
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    let plan = r.desk.view(&t.key).unwrap().plan_model.unwrap();
    assert_eq!((plan.asked, plan.used, plan.differs), (None, None, false));
    r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap();
    built(&r, &t.key).await;
    assert_eq!(models(&r), ["plan -", "edit -"]);
    let build = r.desk.view(&t.key).unwrap().build_model.unwrap();
    assert_eq!((build.asked, build.used), (None, None));
}

#[tokio::test]
async fn a_security_ticket_is_built_with_the_security_model() {
    let r = build_rig().await;
    tool(&r, "", "## Plan\n1. Change crates/kagentd/src/agent_api/mod.rs.\n");
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    assert!(e.security, "{e:?}");
    r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap();
    built(&r, &t.key).await;
    assert_eq!(models(&r), ["plan fable", "edit opus"]);
}

#[tokio::test]
async fn a_team_build_ignores_the_build_model() {
    let r = build_rig().await;
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    r.coders.register(std::sync::Arc::new(crate::coders::adapter::fake::Fake { tool: kagent_core::agent::children::CoderTool::Codex, ..crate::coders::adapter::fake::Fake::claude() }));
    let view = r.desk.go_with(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow, Some(Build::Team)).await.unwrap();
    let engine = r.desk.engine.get().unwrap();
    let run = engine.get(view.build_run.as_deref().unwrap()).unwrap();
    assert_eq!(run.workflow, TEAM_WORKFLOW);
    assert_eq!(run.definition.step(Role::Implementer).and_then(|s| s.model.clone()), None);
    let _ = engine.stop_run(&run.id).await;
}

#[test]
fn a_model_that_could_be_read_as_a_flag_is_refused_in_the_settings() {
    for key in ["planModel", "buildModel", "securityBuildModel"] {
        for bad in ["--x", "-p", "a b", "a\nb", "x;rm", "p::m m"] {
            let mut s = crate::settings::Settings::defaults();
            let err = s.patch(json!({"desk": {key: bad}}));
            assert!(err.is_err(), "{key} {bad:?}");
        }
        crate::settings::Settings::defaults().patch(json!({"desk": {key: "claude-opus-9.9"}})).unwrap();
        crate::settings::Settings::defaults().patch(json!({"desk": {key: ""}})).unwrap();
    }
}
