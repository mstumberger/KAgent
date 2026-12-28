//! The owner's route that protects more paths of a run (workflows.md section 31.1): what it takes, what it refuses with which status, and
//! that nothing takes a protection away.

use std::sync::Arc;

use axum::http::StatusCode;
use kagent_core::workflow::protect::By;
use kagent_core::workflow::{Definition, RunState};
use serde_json::json;

use super::tests::{rig, rig_seeded, sample, Hang};
use super::{http, protect};
use crate::server::HttpError;

const GUARDED: &str = "name: guarded\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    protect: [scripts/gate.sh, \"tests/**\"]\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n";

fn status<T: std::fmt::Debug>(r: Result<T, HttpError>) -> (StatusCode, String) {
    let HttpError(s, _, m) = r.unwrap_err();
    (s, m)
}

#[tokio::test]
async fn the_route_adds_and_refuses_with_a_status_that_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().to_string_lossy().to_string();
    let (runs, _d) = rig_seeded(Arc::new(Hang), &[sample(&project, RunState::Paused, vec![])]).await;
    let e = &runs.engine;
    let id = "run_abcd1234";
    let run = protect::add(e, id, &json!({"patterns": ["scripts/gate.sh", "tests/"]})).await.unwrap();
    assert_eq!(run.protected.iter().map(|p| (p.pattern.as_str(), p.by)).collect::<Vec<_>>(), [("scripts/gate.sh", By::Owner), ("tests", By::Owner)]);
    assert_eq!(http::run_json(&run)["protected"][0]["by"], "owner");
    let bad = |b: serde_json::Value| async move { status(protect::add(e, id, &b).await) };
    for (body, said) in [
        (json!({}), "patterns"),
        (json!({"patterns": "scripts"}), "expected {patterns: [...]}"),
        (json!({"patterns": ["a"], "remove": ["tests"]}), "unknown field `remove`"),
        (json!({"patterns": []}), "1 to 50 patterns"),
        (json!({"patterns": ["ok", "../x"]}), "protect[1]"),
        (json!({"patterns": (0..51).map(|i| format!("f{i}")).collect::<Vec<_>>()}), "50"),
    ] {
        let (s, m) = bad(body.clone()).await;
        assert!(s == StatusCode::BAD_REQUEST && m.contains(said), "{body}: {s} {m}");
    }
    assert_eq!(e.get(id).unwrap().protected.len(), 2, "nothing of a refused list was added");
    assert_eq!(status(protect::add(e, "run_nope", &json!({"patterns": ["a"]})).await).0, StatusCode::NOT_FOUND);
    e.stop_run(id).await.unwrap();
    let (s, m) = status(protect::add(e, id, &json!({"patterns": ["a"]})).await);
    assert!(s == StatusCode::CONFLICT && m.contains("the run is stopped"), "{s} {m}");
}

/// The route is asked by POST only, so axum answers 405 to DELETE and PUT.
#[test]
fn the_route_takes_a_post_and_nothing_else() {
    let routes: Vec<&str> = include_str!("../server.rs").lines().filter(|l| l.contains("/protect\"")).map(str::trim).collect();
    assert_eq!(routes, [".route(\"/runs/{id}/protect\", post(crate::runs::protect::post))"]);
}

/// What the page can send to a run leaves its protections as they were, and so does a definition saved with fewer (the engine's own acts:
/// `protect_add.rs` in the core's tests).
#[tokio::test]
async fn nothing_the_page_sends_takes_a_protection_away() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().to_string_lossy().to_string();
    let (runs, _d) = rig_seeded(Arc::new(Hang), &[sample(&project, RunState::Paused, vec![])]).await;
    let (e, id) = (&runs.engine, "run_abcd1234");
    let all = protect::add(e, id, &json!({"patterns": ["scripts/gate.sh", "tests/"]})).await.unwrap().protected;
    let kept = |after: &str| assert_eq!(e.get(id).unwrap().protected, all, "after {after}");
    protect::add(e, id, &json!({"patterns": ["tests"]})).await.unwrap();
    kept("a shorter list");
    for body in [json!({"patterns": [], "replace": true}), json!({"patterns": ["-tests"], "remove": ["tests"]}), json!({"protected": []}), json!({"patterns": ["!tests"], "protected": []})] {
        assert!(protect::add(e, id, &body).await.is_err(), "{body}");
        kept(&body.to_string());
    }
    let _ = http::plan(e, id, &json!({"action": "approve", "protected": []}));
    let _ = http::decision(e, id, "T1", &json!({"choice": "accept", "protected": []})).await;
    let _ = http::answer(e, id, "q", &json!({"text": "x", "protected": []}));
    kept("the other routes of a run");
    e.stop_run(id).await.unwrap();
    kept("a stop");
}

#[tokio::test]
async fn a_definition_keeps_its_protected_paths_through_a_save_and_a_read() {
    let (runs, _dir) = rig().await;
    let def = Definition::parse(GUARDED, "guarded", &|_, _| true).unwrap();
    let body = serde_json::to_value(&def).unwrap();
    assert_eq!(body["steps"][0]["protect"], json!(["scripts/gate.sh", "tests/**"]));
    runs.create(&json!({"definition": body})).unwrap();
    let (defs, invalid) = runs.workflows();
    assert!(invalid.is_empty(), "{invalid:?}");
    assert_eq!(defs.iter().find(|(d, _)| d.name == "guarded").unwrap().0.steps[0].protect, ["scripts/gate.sh", "tests/**"]);
    let mut bad = body.clone();
    bad["name"] = json!("bad");
    bad["steps"][0]["protect"] = json!(["/etc/passwd"]);
    let (s, m) = status(runs.create(&json!({"definition": bad})));
    assert!(s == StatusCode::BAD_REQUEST && m.starts_with("steps[0].protect[0]"), "{s} {m}");
}

#[test]
fn the_runs_json_leaves_the_hashes_out() {
    let mut run = sample("/p", RunState::Working, vec![super::tests::task("T1", &[], kagent_core::workflow::TaskState::Implementing)]);
    run.tasks[0].protect_base = Some(Default::default());
    run.protect_base = Some(Default::default());
    assert_eq!(serde_json::to_string(&run).unwrap().matches("protectBase").count(), 2);
    assert!(!http::run_json(&run).to_string().contains("protectBase"));
}
