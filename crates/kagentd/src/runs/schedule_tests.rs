//! The schedule of a workflow (workflows.md section 12.4): the routes' functions, the task it makes, and what the runner does with it.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Local, TimeZone};
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::tests::{rig, rig_with, Hang};
use super::Starter;
use crate::tasks::runner::{Deliverer, Runner, TaskRunner, TurnEnd};
use crate::tasks::store::policy::Word;
use crate::tasks::store::{RunStatus, SessionPolicy, Target, TaskStore};

pub(super) fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 23, 10, 0, 0).unwrap()
}

pub(super) fn store(dir: &std::path::Path) -> Arc<TaskStore> {
    TaskStore::load(dir, broadcast::channel(64).0, Default::default())
}

struct Never(broadcast::Sender<AgentEvent>);

#[async_trait]
impl TaskRunner for Never {
    async fn session(&self, _p: SessionPolicy, _t: &str, _e: Option<&str>) -> anyhow::Result<String> {
        anyhow::bail!("a workflow task has no session")
    }
    async fn leave_out(&self, _s: &str, _o: &kagent_core::session::context_off::ContextOff) -> anyhow::Result<()> {
        anyhow::bail!("a workflow task has no session")
    }
    async fn send(&self, _s: &str, _p: &str) -> anyhow::Result<()> {
        anyhow::bail!("a workflow task has no turn")
    }
    async fn wait_idle(&self, _s: &str) -> TurnEnd {
        panic!("a workflow task has no turn")
    }
    async fn cancel(&self, _s: &str) -> bool {
        false
    }
    async fn deny(&self, _r: &str, _why: &str) -> bool {
        false
    }
    async fn parent_of(&self, _: &str) -> Option<String> {
        None
    }
    async fn open_children(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn waiting_cards(&self) -> Vec<kagent_core::permission::ApprovalRequest> {
        Vec::new()
    }
    fn events(&self) -> broadcast::Receiver<AgentEvent> {
        self.0.subscribe()
    }
}

struct Silent;

#[async_trait]
impl Deliverer for Silent {
    async fn deliver(&self, _n: crate::notify::Notification) {
        panic!("a started workflow announces nothing: the run does")
    }
}

pub(super) fn runner(store: &Arc<TaskStore>, runs: &Arc<super::Runs>) -> Arc<Runner> {
    Arc::new(Runner { store: store.clone(), runner: Arc::new(Never(broadcast::channel(4).0)), deliver: Arc::new(Silent), now: Arc::new(now), checks: None, workflows: Some(Arc::new(Starter::new(runs.clone()))), self_job: None })
}

pub(super) fn body(project: &std::path::Path) -> Value {
    json!({"schedule": "weekdays 08:30", "goal": "Check the dependencies and report.", "project": project.to_string_lossy()})
}

async fn go(runner: &Arc<Runner>, store: &Arc<TaskStore>, name: &str) -> (RunStatus, String) {
    go_task(runner, store, &format!("task_wf_{name}")).await
}

pub(super) async fn go_task(runner: &Arc<Runner>, store: &Arc<TaskStore>, id: &str) -> (RunStatus, String) {
    store.request_run(id).unwrap();
    for task in store.claim(now(), 4) {
        runner.run(&task, Duration::from_secs(60)).await;
    }
    let t = store.get(id).unwrap();
    (t.last_status.unwrap(), t.last_result.unwrap_or_default())
}

#[tokio::test]
async fn a_schedule_is_made_changed_shown_and_removed_with_its_definition() {
    let (runs, dir) = rig().await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    assert!(runs.put_schedule(&tasks, Target::Workflow("plan-only"), &body(&project)).await.unwrap(), "made");
    let t = tasks.get("task_wf_plan-only").unwrap();
    assert_eq!((t.kind.as_str(), t.title.as_str(), t.what.as_str(), t.enabled, t.schedule_text().as_str()), ("workflow", "Workflow: plan-only", "Check the dependencies and report.", true, "weekdays at 08:30"));
    assert_eq!(t.workflow.unwrap().project, std::fs::canonicalize(&project).unwrap().to_string_lossy());
    let mut again = body(&project);
    again["schedule"] = json!("every monday 09:00");
    again["enabled"] = json!(false);
    assert!(!runs.put_schedule(&tasks, Target::Workflow("plan-only"), &again).await.unwrap(), "changed, not made again");
    assert_eq!(tasks.list().len(), 1);
    // The page sends back the text it was shown: the schedule stays as it is.
    let mut same = body(&project);
    same["schedule"] = json!("mon at 09:00");
    same["goal"] = json!("A new goal.");
    runs.put_schedule(&tasks, Target::Workflow("plan-only"), &same).await.unwrap();
    assert_eq!(tasks.get("task_wf_plan-only").unwrap().what, "A new goal.");
    let t = tasks.get("task_wf_plan-only").unwrap();
    assert_eq!((t.schedule_text().as_str(), t.enabled), ("mon at 09:00", false));
    let shown = runs.schedule_summary(&tasks, Target::Workflow("plan-only"));
    assert_eq!((shown["enabled"].clone(), shown["scheduleText"].clone(), shown["problem"].clone(), shown["runs"].clone()), (json!(false), json!("mon at 09:00"), Value::Null, json!([])));
    assert_eq!(runs.schedule_summary(&tasks, Target::Workflow("plan-only"))["goal"], "A new goal.");
    assert_eq!(runs.schedule_summary(&tasks, Target::Workflow("review-only")), Value::Null);
    // The list of workflows carries it.
    assert_eq!(super::http::workflows_json(&runs, &tasks)["workflows"].as_array().unwrap().iter().find(|w| w["name"] == "plan-only").unwrap()["schedule"]["id"], "task_wf_plan-only");
    // Deleting the definition takes the schedule with it; a shipped one is deleted by nobody.
    runs.duplicate("plan-only", &json!({"name": "mine"})).unwrap();
    runs.put_schedule(&tasks, Target::Workflow("mine"), &body(&project)).await.unwrap();
    runs.remove("mine").unwrap();
    runs.drop_schedule(&tasks, Target::Workflow("mine"));
    assert!(tasks.get("task_wf_mine").is_none() && tasks.get("task_wf_plan-only").is_some());
}

#[tokio::test]
async fn a_schedule_that_makes_no_sense_is_refused_with_the_reason_and_nothing_is_stored() {
    let (runs, dir) = rig().await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let bad = |k: &str, v: Value| {
        let mut b = body(&project);
        b[k] = v;
        b
    };
    let long = "g".repeat(8001);
    for (b, name, needle) in [
        (bad("schedule", json!("sometimes")), "plan-only", "Use e.g."),
        (bad("schedule", json!("")), "plan-only", "say when"),
        (bad("schedule", json!("manual")), "plan-only", "say when"),
        (bad("goal", json!("  ")), "plan-only", "goal: 1 to 8000"),
        (bad("goal", json!(long)), "plan-only", "goal: 1 to 8000"),
        (bad("project", json!("/no/such/folder")), "plan-only", "not a directory"),
        (bad("project", json!("relative")), "plan-only", "absolute"),
        (bad("extra", json!(1)), "plan-only", "unknown field `extra`"),
        (body(&project), "ghost", "the workflow 'ghost' is not usable: it was deleted"),
        (body(&project), "../x", "name: lower case letters"),
    ] {
        let err = runs.put_schedule(&tasks, Target::Workflow(name), &b).await;
        let crate::server::HttpError(status, _, msg) = err.unwrap_err();
        assert!(status == axum::http::StatusCode::BAD_REQUEST && msg.contains(needle), "{b}: {msg}");
    }
    assert!(tasks.list().is_empty());
}

#[tokio::test]
async fn the_tasks_page_and_the_tool_change_only_the_switch_of_a_workflow_schedule() {
    use kagent_core::tool::{Tool, ToolContext};
    let (runs, dir) = rig().await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    runs.put_schedule(&tasks, Target::Workflow("plan-only"), &body(&project)).await.unwrap();
    let id = "task_wf_plan-only";
    // The Tasks routes: the switch yes, the rest no; the kind cannot be made by hand.
    for patch in [json!({"what": "rm -rf"}), json!({"schedule": "every 5m"}), json!({"title": "x"}), json!({"kind": "agent"}), json!({"timeoutMin": 5})] {
        let e = tasks.update(id, patch.clone(), now()).unwrap_err().to_string();
        assert!(e.contains("changed by the owner on Settings -> Workflows"), "{patch}: {e}");
    }
    assert!(!tasks.update(id, json!({"enabled": false}), now()).unwrap().enabled);
    let e = tasks.add(crate::tasks::store::TaskInput::parse(json!({"what": "x", "kind": "workflow"})).unwrap(), now()).unwrap_err().to_string();
    assert!(e.contains("kind must be agent or remind"), "{e}");
    // The agent's tool: look, pause, cancel; nothing else.
    let tool = crate::tasks::TasksTool::new(tasks.clone());
    let call = |input: Value| {
        let tool = &tool;
        async move {
            let out = tool.call(input, ToolContext::standalone(Duration::from_secs(5), 1 << 20)).await.unwrap();
            (out.content, out.is_error)
        }
    };
    let (out, error) = call(json!({"action": "add", "what": "x", "kind": "workflow", "schedule": "every day"})).await;
    assert!(error && out.contains("kind must be agent or remind"), "{out}");
    assert!(!call(json!({"action": "list"})).await.1 && !call(json!({"action": "history", "id": id})).await.1 && !call(json!({"action": "pause", "id": id})).await.1);
    for action in ["update", "resume", "run", "done", "delete"] {
        let (out, error) = call(json!({"action": action, "id": &id[..12], "what": "x", "enabled": true})).await;
        assert!(error && out.contains("changed by the owner on Settings -> Workflows"), "{action}: {out}");
    }
    let t = tasks.get(id).unwrap();
    assert!(!t.enabled && t.what == "Check the dependencies and report.", "nothing of the refused calls changed it");
    // The owner may delete an orphan on the Tasks page.
    tasks.delete(id).unwrap();
}

#[tokio::test]
async fn a_scheduled_run_starts_without_a_conversation_skips_while_one_goes_and_stops_like_any_run() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    runs.put_schedule(&tasks, Target::Workflow("plan-only"), &body(&project)).await.unwrap();
    let runner = runner(&tasks, &runs);
    let (status, result) = go(&runner, &tasks, "plan-only").await;
    assert_eq!(status, RunStatus::Ok);
    let id = result.strip_prefix("started ").unwrap_or_else(|| panic!("{result}")).to_string();
    let run = runs.engine.get(&id).unwrap();
    assert_eq!((run.schedule.as_deref(), run.origin_session.clone(), run.goal.as_str(), run.workflow.as_str()), (Some("task_wf_plan-only"), None, "Check the dependencies and report.", "plan-only"));
    // The schedule's page: the last run with a link and the run's state now.
    let shown = runs.schedule_summary(&tasks, Target::Workflow("plan-only"));
    assert_eq!((shown["runs"][0]["runId"].clone(), shown["runs"][0]["runState"].clone()), (json!(id), json!("planning")), "{shown}");
    // Still going: this time is skipped, and the record says so; no second run exists.
    let (status, result) = go(&runner, &tasks, "plan-only").await;
    assert_eq!(status, RunStatus::Ok);
    assert!(result.starts_with(&format!("skipped: {id} of this schedule is still going")), "{result}");
    assert_eq!(runs.engine.list(None).len(), 1);
    // Stop (what stop-all does to a run's workers, and what the board's Stop does): the next time starts a new one.
    runs.engine.stop_run(&id).await.unwrap();
    let (_, result) = go(&runner, &tasks, "plan-only").await;
    assert!(result.starts_with("started run_") && !result.contains(&id), "{result}");
    assert_eq!(runs.engine.list(None).len(), 2);
    for r in runs.engine.list(None) {
        let _ = runs.engine.stop_run(&r.id).await;
    }
}

#[tokio::test]
async fn a_schedule_whose_definition_is_gone_or_invalid_or_whose_folder_is_gone_does_not_run_and_says_why() {
    let (runs, dir) = rig().await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    runs.duplicate("plan-only", &json!({"name": "mine"})).unwrap();
    runs.put_schedule(&tasks, Target::Workflow("mine"), &body(&project)).await.unwrap();
    let runner = runner(&tasks, &runs);
    // Invalid on disk.
    let file = dir.path().join("workflows/mine.yaml");
    let good = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, good.replace("role: planner", "role: boss")).unwrap();
    let (status, result) = go(&runner, &tasks, "mine").await;
    assert_eq!(status, RunStatus::Failed);
    assert!(result.starts_with("the workflow 'mine' is not usable: steps[0]: unknown variant `boss`"), "{result}");
    assert!(runs.schedule_summary(&tasks, Target::Workflow("mine"))["problem"].as_str().unwrap().contains("unknown variant `boss`"));
    // Deleted on disk.
    std::fs::remove_file(&file).unwrap();
    let (status, result) = go(&runner, &tasks, "mine").await;
    assert_eq!((status, result.as_str()), (RunStatus::Failed, "the workflow 'mine' is not usable: it was deleted"));
    // Back, and the folder is gone.
    std::fs::write(&file, good).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let (status, result) = go(&runner, &tasks, "mine").await;
    assert!(status == RunStatus::Failed && result.contains("not a directory"), "{result}");
    assert!(runs.engine.list(None).is_empty(), "no run was started by any of them");
}

#[tokio::test]
async fn the_limit_of_active_runs_applies_to_a_scheduled_run() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    for name in ["plan-only", "review-only", "implement-review"] {
        runs.put_schedule(&tasks, Target::Workflow(name), &body(&project)).await.unwrap();
    }
    let runner = runner(&tasks, &runs);
    let mut results = Vec::new();
    for name in ["plan-only", "review-only", "implement-review"] {
        results.push(go(&runner, &tasks, name).await);
    }
    assert!(results[0].1.starts_with("started ") && results[1].1.starts_with("started "), "{results:?}");
    assert!(results[2].0 == RunStatus::Failed && results[2].1.contains("2 runs are active already (workflows.maxRuns)"), "{results:?}");
    for r in runs.engine.list(None) {
        let _ = runs.engine.stop_run(&r.id).await;
    }
}

/// workflows.md section 16.3: a schedule cannot be shown the card of check commands that are not approved: nothing starts.
#[tokio::test]
async fn a_scheduled_run_with_check_commands_not_approved_does_not_start() {
    let (runs, dir) = rig().await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(dir.path().join("workflows")).unwrap();
    let text = "name: chk\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\nchecks:\n  - name: unit\n    argv: [make, test]\n";
    std::fs::write(dir.path().join("workflows/chk.yaml"), text).unwrap();
    runs.put_schedule(&tasks, Target::Workflow("chk"), &body(&project)).await.unwrap();
    let (status, result) = go(&runner(&tasks, &runs), &tasks, "chk").await;
    assert!(status == RunStatus::Failed && result.contains("not approved for this project"), "{result}");
    assert!(runs.engine.list(None).is_empty(), "no run was made");
}

/// automations.md section 10: every time of a schedule that did not start a run is a decision; the run history keeps what it had.
#[tokio::test]
async fn a_scheduled_time_that_starts_nothing_is_a_decision() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    runs.put_schedule(&tasks, Target::Workflow("plan-only"), &body(&project)).await.unwrap();
    let runner = runner(&tasks, &runs);
    let id = "task_wf_plan-only";
    // The times of the schedule, taken one after another from its `nextRun`.
    let pass = |runner: Arc<Runner>, tasks: Arc<TaskStore>| async move {
        let slot = tasks.get(id).unwrap().next_run.unwrap();
        for task in tasks.claim_with(slot, 4, &runner.others()) {
            runner.run(&task, Duration::from_secs(60)).await;
        }
        tasks.get(id).unwrap()
    };
    let t = pass(runner.clone(), tasks.clone()).await;
    assert!(t.decisions.is_empty() && t.last_result.unwrap().starts_with("started run_"));
    let t = pass(runner.clone(), tasks.clone()).await;
    assert_eq!(t.last_status, Some(RunStatus::Ok), "no run status of its own");
    assert!(t.last_result.unwrap().starts_with("skipped: run_"));
    assert_eq!(t.decisions.len(), 1);
    assert_eq!(t.decisions[0].decision, Word::Overlap);
    assert_eq!(t.decisions[0].run.as_deref(), Some(runs.engine.list(None)[0].id.as_str()));
    let shown = runs.schedule_summary(&tasks, Target::Workflow("plan-only"));
    assert_eq!((shown["decisions"][0]["decision"].clone(), shown["policy"]["missed"].clone()), (json!("overlap"), json!("skip")));
    for r in runs.engine.list(None) {
        let _ = runs.engine.stop_run(&r.id).await;
    }
}

#[tokio::test]
async fn a_deleted_definition_is_a_not_usable_decision_and_maxruns_a_refused_one() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    runs.duplicate("plan-only", &json!({"name": "mine"})).unwrap();
    for name in ["plan-only", "review-only", "implement-review", "mine"] {
        runs.put_schedule(&tasks, Target::Workflow(name), &body(&project)).await.unwrap();
    }
    std::fs::remove_file(dir.path().join("workflows/mine.yaml")).unwrap();
    let runner = runner(&tasks, &runs);
    let slot = tasks.get("task_wf_mine").unwrap().next_run.unwrap();
    for task in tasks.claim_with(slot, 4, &runner.others()) {
        runner.run(&task, Duration::from_secs(60)).await;
    }
    let decisions = |name: &str| tasks.decisions(&format!("task_wf_{name}")).unwrap();
    assert_eq!(decisions("mine")[0].decision, Word::NotUsable);
    assert_eq!(decisions("mine")[0].reason, "the workflow 'mine' is not usable: it was deleted");
    // Two runs at most: one of the other three is refused by the engine, in its own words.
    let refused: Vec<_> = ["plan-only", "review-only", "implement-review"].iter().flat_map(|n| decisions(n)).collect();
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].decision == Word::Refused && refused[0].reason.contains("(workflows.maxRuns)"), "{refused:?}");
    for r in runs.engine.list(None) {
        let _ = runs.engine.stop_run(&r.id).await;
    }
}

#[tokio::test]
async fn the_put_takes_a_policy_keeps_it_when_left_out_and_refuses_an_unknown_key() {
    let (runs, dir) = rig().await;
    let tasks = store(dir.path());
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let mut with = body(&project);
    with["policy"] = json!({"missed": "catch_up_one", "cooldownSec": 600});
    runs.put_schedule(&tasks, Target::Workflow("plan-only"), &with).await.unwrap();
    runs.put_schedule(&tasks, Target::Workflow("plan-only"), &body(&project)).await.unwrap();
    let policy = runs.schedule_summary(&tasks, Target::Workflow("plan-only"))["policy"].clone();
    assert_eq!((policy["missed"].clone(), policy["cooldownSec"].clone()), (json!("catch_up_one"), json!(600)));
    for (bad, needle) in [(json!({"nope": 1}), "unknown field `nope`"), (json!({"cooldownSec": 604801}), "cooldownSec must be between")] {
        let mut b = body(&project);
        b["policy"] = bad;
        let crate::server::HttpError(status, _, msg) = runs.put_schedule(&tasks, Target::Workflow("plan-only"), &b).await.unwrap_err();
        assert!(status == axum::http::StatusCode::BAD_REQUEST && msg.contains(needle), "{msg}");
    }
}
