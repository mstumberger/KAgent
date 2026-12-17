//! H6 in the daemon (workflows.md section 19.4): the run carries what each task will get, the definition's `hard` worker is served and read back, and
//! the owner's task edit takes a class and nothing else. The engine's behaviour is tested in `kagent-core/tests/workflow/class.rs`.

use axum::http::StatusCode;
use kagent_core::workflow::class::{HardWorker, TaskClass};
use kagent_core::workflow::definition::{Kind, WorkerRef};
use kagent_core::workflow::model::TaskState;
use kagent_core::workflow::{Role, RunState};
use serde_json::json;

use super::tests::{rig, sample, task};

#[test]
fn the_run_says_what_each_task_will_get_and_whether_its_class_picked_it() {
    let mut hard = task("T2", &[], TaskState::Waiting);
    hard.class = TaskClass::Hard;
    let mut run = sample("/p", RunState::AwaitingApproval, vec![task("T1", &[], TaskState::Waiting), hard]);
    let v = super::http::run_json(&run);
    assert_eq!((v["hasClasses"].clone(), v["tasks"][1]["class"].clone(), v["tasks"][1]["assigned"]["byClass"].clone(), v["tasks"][1]["assigned"]["worker"].clone()), (json!(false), json!("hard"), json!(false), json!("subagent:implementer")), "one worker: shown, not used");
    let step = run.definition.steps.iter_mut().find(|s| s.role == Role::Implementer).unwrap();
    step.hard = Some(HardWorker { worker: WorkerRef { kind: Kind::Subagent, profile: "general".into() }, model: Some("p::strong".into()) });
    let v = super::http::run_json(&run);
    assert_eq!(v["hasClasses"], json!(true));
    assert_eq!((v["tasks"][0]["assigned"]["worker"].clone(), v["tasks"][0]["assigned"]["byClass"].clone()), (json!("subagent:implementer"), json!(true)));
    assert_eq!((v["tasks"][1]["assigned"]["worker"].clone(), v["tasks"][1]["assigned"]["model"].clone(), v["tasks"][1]["classBy"].clone(), v["tasks"][1]["classFixed"].clone()), (json!("subagent:general"), json!("p::strong"), json!("planner"), json!(false)));
    // The definition with its second worker is what the form is served and what it posts back.
    let back: kagent_core::workflow::Definition = serde_json::from_value(serde_json::to_value(&run.definition).unwrap()).unwrap();
    assert_eq!(back, run.definition);
}

#[tokio::test]
async fn the_plan_route_takes_a_class_per_task_and_no_other_field_that_could_name_a_worker() {
    let (runs, _dir) = rig().await;
    let e = &runs.engine;
    // The shape is read before the run is looked up: a good body reaches the engine (404: no such run), a body that adds a name does not.
    let ok = super::http::plan(e, "run_x", &json!({"action": "approve", "tasks": [{"id": "T1", "title": "t", "class": "hard"}]}));
    assert_eq!(ok.unwrap_err().0, StatusCode::NOT_FOUND);
    for extra in [json!({"id": "T1", "worker": "general"}), json!({"id": "T1", "model": "evil::model"}), json!({"id": "T1", "route": "r"}), json!({"id": "T1", "budget": {"requests": 99999}}), json!({"id": "T1", "class": 3})] {
        let err = super::http::plan(e, "run_x", &json!({"action": "approve", "tasks": [extra.clone()]})).unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST, "{extra}");
    }
}
