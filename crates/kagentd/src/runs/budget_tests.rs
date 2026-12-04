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
