//! The owner's routes of a task at a budget (workflows.md section 17.6): the bodies, and what an unknown run says. The engine's behaviour is
//! tested in `kagent-core/tests/workflow/budget_owner.rs`.

use axum::http::StatusCode;
use serde_json::json;

use super::tests::rig;

#[tokio::test]
async fn the_bodies_are_checked_by_shape_and_an_unknown_run_is_not_found() {
    let (runs, _dir) = rig().await;
    let e = &runs.engine;
    let status = |r: Result<kagent_core::workflow::Run, crate::server::HttpError>| r.unwrap_err().0;
    // A body with a field the route does not know, with no scope, or with money in it: 400 and nothing happens.
    for body in [json!({"requests": 5}), json!({"scope": "run", "cost": 1}), json!({"scope": "everything", "requests": 5}), json!("x")] {
        assert_eq!(status(super::budget::raise(e, "run_x", "T1", &body)), StatusCode::BAD_REQUEST, "{body}");
    }
    for body in [json!({"requests": 5}), json!({"model": "a::b", "cost": 1}), json!({"model": 5})] {
        assert_eq!(status(super::budget::switch(e, "run_x", "T1", &body)), StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(status(super::budget::raise(e, "run_x", "T1", &json!({"scope": "task", "requests": 5}))), StatusCode::NOT_FOUND);
    assert_eq!(status(super::budget::switch(e, "run_x", "T1", &json!({"model": "a::b", "requests": 5}))), StatusCode::NOT_FOUND);
}

#[test]
fn the_run_carries_the_limits_that_apply_and_a_waiting_task_makes_the_row_need_the_owner() {
    use kagent_core::workflow::budget::{Hold, HoldKind, Scope};
    use kagent_core::workflow::model::{Park, RunState, TaskState};
    let mut run = super::tests::sample("/p", RunState::Parked, vec![super::tests::task("T1", &[], TaskState::Parked)]);
    // Nothing limited: `budget` is null and the row says nothing is waiting.
    assert!(super::http::run_json(&run)["budget"].is_null());
    assert_eq!((super::http::summary(&run)["waiting"].clone(), super::http::summary(&run)["needsOwner"].clone()), (json!(false), json!(false)));
    run.definition.budget.task.requests = Some(10);
    run.tasks[0].usage.requests = Some(10);
    let hold = Hold { kind: HoldKind::Budget, scope: Scope::Task, unit: "requests".into(), used: 10, limit: 10, over: 0 };
    run.tasks[0].park = Some(Park { reason: hold.reason(), until: None, since: chrono::Utc::now(), stage: TaskState::Implementing, auto: false, hold: Some(hold) });
    let v = super::http::run_json(&run);
    assert_eq!((v["budget"]["tasks"]["T1"]["limits"]["requests"].clone(), v["budget"]["tasks"]["T1"]["used"]["requests"].clone(), v["tasks"][0]["park"]["hold"]["unit"].clone()), (json!(10), json!(10), json!("requests")));
    let row = super::http::summary(&run);
    assert_eq!((row["waiting"].clone(), row["needsOwner"].clone()), (json!(true), json!(true)));
}
