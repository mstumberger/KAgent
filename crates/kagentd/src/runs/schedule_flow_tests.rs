//! The schedule of a flow (flows.md section 3.2, security work): the code of a workflow's, what the start node allows, and nobody there.

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::schedule_tests::{body, go_task, runner, store};
use super::tests::{rig, rig_with, Hang};
use crate::server::HttpError;
use crate::tasks::store::{RunStatus, Target};

const MINE: Target = Target::Flow("mine");
const TASK: &str = "task_fl_mine";

fn flow(by: Value) -> Value {
    json!({"definition": {"name": "mine", "description": "d", "nodes": [
        {"id": "start", "kind": "start", "by": by},
        {"id": "a", "kind": "worker", "worker": {"kind": "subagent", "profile": "implementer"}, "prompt": "one"},
        {"id": "done", "kind": "end", "result": "ok"}
    ], "edges": [{"from": "start", "to": "a"}, {"from": "a", "to": "done"}]}})
}

#[tokio::test]
async fn a_schedule_of_a_flow_is_made_only_when_its_start_allows_it_and_goes_with_it() {
    let (runs, dir) = rig().await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let put = async |b: &Value| runs.put_schedule(&tasks, MINE, b).await.map_err(|HttpError(s, _, m)| (s, m));
    let (status, why) = put(&body(&project)).await.unwrap_err();
    assert!(status == StatusCode::BAD_REQUEST && why.contains("the flow 'mine' is not usable: no flow 'mine'"), "{why}");
    runs.create_flow(&flow(json!(["hand", "trigger"]))).unwrap();
    assert_eq!(put(&body(&project)).await.unwrap_err().1, "the flow `mine` is not started by a schedule: its start node allows hand, trigger");
    assert!(tasks.get(TASK).is_none(), "nothing was stored");
    runs.replace_flow("mine", &flow(json!(["schedule"]))).unwrap();
    for (field, bad) in [("goal", json!("")), ("schedule", json!("")), ("project", json!("/no/such/folder")), ("attended", json!(true))] {
        let mut b = body(&project);
        b[field] = bad;
        assert_eq!(put(&b).await.unwrap_err().0, StatusCode::BAD_REQUEST, "{field}");
    }
    assert!(put(&body(&project)).await.unwrap(), "made");
    assert!(!put(&body(&project)).await.unwrap(), "changed, not made again");
    let t = tasks.get(TASK).unwrap();
    assert_eq!((t.title.as_str(), t.kind.as_str(), t.workflow.as_ref().unwrap().flow), ("Flow: mine", "workflow", true));
    // A workflow of the same name would be another task.
    assert!(tasks.workflow_task(Target::Workflow("mine")).is_none() && tasks.workflow_task(MINE).is_some());
    assert_eq!(runs.schedule_summary(&tasks, MINE)["problem"], Value::Null);
    runs.remove_flow("mine").unwrap();
    runs.drop_schedule(&tasks, MINE);
    assert!(tasks.get(TASK).is_none());
}

#[test]
fn the_task_of_a_workflow_is_stored_as_before() {
    let job: crate::tasks::store::WorkflowJob = serde_json::from_value(json!({"name": "a", "project": "/p"})).unwrap();
    assert_eq!(job.target(), Target::Workflow("a"));
    assert_eq!(serde_json::to_value(&job).unwrap(), json!({"name": "a", "project": "/p"}));
}

#[tokio::test]
async fn a_scheduled_flow_runs_with_nobody_there_skips_while_one_goes_and_asks_its_start_node_again() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    runs.create_flow(&flow(json!(["schedule"]))).unwrap();
    runs.put_schedule(&tasks, MINE, &body(&project)).await.unwrap();
    let runner = runner(&tasks, &runs);
    let (status, result) = go_task(&runner, &tasks, TASK).await;
    assert_eq!(status, RunStatus::Ok, "{result}");
    let run = runs.engine.list(None).pop().unwrap();
    assert_eq!((run.schedule.as_deref(), run.workflow.as_str(), run.flow.as_ref().unwrap().attended), (Some(TASK), "mine", false));
    // A held one is still going too: the next time adds none.
    assert!(runs.engine.hold_unattended(&run.id, "`shell` needs your approval"));
    let (_, result) = go_task(&runner, &tasks, TASK).await;
    assert!(result.starts_with(&format!("skipped: {} of this schedule is still going", run.id)), "{result}");
    runs.engine.stop_run(&run.id).await.unwrap();
    // The start node was changed after the save.
    runs.replace_flow("mine", &flow(json!(["hand"]))).unwrap();
    let (status, result) = go_task(&runner, &tasks, TASK).await;
    assert_eq!((status, result.as_str()), (RunStatus::Failed, "the flow `mine` is not started by a schedule: its start node allows hand"));
    assert_eq!(runs.engine.list(None).len(), 1);
}
