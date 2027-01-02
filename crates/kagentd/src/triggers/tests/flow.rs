//! A graph flow as the target of a trigger (flows.md section 3.3, security work): every rule of a workflow's trigger, on the real engine.

use super::run::{ended, over};
use super::*;
use crate::runs::tests::{rig_seeded, rig_with, Hang};
use crate::runs::Runs;
use crate::sections::TaskApproval;
use crate::server::HttpError;
use crate::triggers::start::EngineStarter;
use axum::http::StatusCode;
use kagent_core::workflow::{Run, RunState};
use serde_json::{json, Value};

/// start -> a worker of `looker` -> the workflow `plan-only` -> done.
fn definition(by: Value, prompt: &str) -> Value {
    json!({"definition": {"name": "mine", "description": "d", "budget": {"run": {"requests": 50}}, "nodes": [
        {"id": "start", "kind": "start", "by": by},
        {"id": "a", "kind": "worker", "worker": {"kind": "subagent", "profile": "looker"}, "prompt": prompt},
        {"id": "sub", "kind": "workflow", "workflow": "plan-only", "goal": "{{input.goal}}"},
        {"id": "done", "kind": "end", "result": "ok"}
    ], "edges": [{"from": "start", "to": "a"}, {"from": "a", "to": "sub"}, {"from": "sub", "to": "done"}]}})
}

async fn profile(runs: &Arc<Runs>, prompt: &str) {
    let body = json!({"description": "d", "prompt": prompt, "toolGroups": ["files"], "model": "", "maxIterations": 10, "output": null});
    crate::subagents::http::put(runs.profile_hub(), "looker", &body, |_| true).await.map_err(|e| e.2).unwrap();
}

struct Flow {
    runs: Arc<Runs>,
    t: Arc<Triggers>,
    project: String,
    dir: tempfile::TempDir,
}

impl Flow {
    async fn new(seed: &[Run]) -> Flow {
        let (runs, dir) = if seed.is_empty() { rig_with(Arc::new(Hang)).await } else { rig_seeded(Arc::new(Hang), seed).await };
        profile(&runs, "Read only.").await;
        runs.create_flow(&definition(json!(["hand", "trigger"]), "Look.")).unwrap();
        let project = dir.path().join("proj");
        std::fs::create_dir_all(&project).unwrap();
        Flow { t: over(&runs, dir.path()), project: std::fs::canonicalize(project).unwrap().to_string_lossy().to_string(), runs, dir }
    }

    fn hash(&self) -> String {
        self.runs.engine.flow_hash(&self.runs.flow("mine").map_err(|e| e.2).unwrap())
    }

    fn body(&self, more: Value) -> Value {
        let mut b = json!({"name": "look", "flow": "mine", "definitionHash": self.hash(), "project": self.project, "goal": "Look.", "source": after_run(), "policy": {"cooldownSec": 0}});
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b
    }

    async fn made(&self) -> String {
        let made = self.t.create(&self.body(json!({}))).await.map_err(|e| e.2).unwrap();
        assert!(!made.enabled, "a new one is off");
        self.t.update(&made.id, &json!({"enabled": true})).await.map_err(|e| e.2).unwrap();
        made.id
    }

    fn mine(&self) -> Vec<Run> {
        self.runs.engine.list(None).into_iter().filter(|r| r.trigger.as_ref().is_some_and(|t| t.id != "trg_other")).collect()
    }

    async fn stop(&self) {
        for run in self.mine().iter().filter(|r| !r.state.is_final()) {
            self.runs.engine.stop_run(&run.id).await.unwrap();
        }
    }

    fn last(&self, id: &str) -> (Word, String) {
        let d = self.t.log.list(id).pop().unwrap();
        (d.decision, d.reason)
    }
}

fn refused<T: std::fmt::Debug>(r: Result<T, HttpError>) -> (StatusCode, String) {
    let HttpError(status, _, why) = r.unwrap_err();
    (status, why)
}

/// What this part must not change: a file of before flows, byte for byte in what is signed.
#[test]
fn a_trigger_file_from_before_flows_loads_with_its_signature_and_is_written_the_same() {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Before {
        id: String,
        name: String,
        enabled: bool,
        workflow: String,
        definition_hash: String,
        approved: std::collections::BTreeMap<String, String>,
        permission_mode: PermissionMode,
        project: String,
        goal: String,
        source: Source,
        policy: TriggerPolicy,
        on_approval: TaskApproval,
    }
    let t = Trigger { id: "trg_0000000a".into(), enabled: true, on_approval: TaskApproval::Wait, ..trigger(after_run()) };
    let before = Before { id: t.id.clone(), name: t.name.clone(), enabled: true, workflow: t.workflow.clone(), definition_hash: t.definition_hash.clone(), approved: t.approved.clone(), permission_mode: t.permission_mode, project: t.project.clone(), goal: t.goal.clone(), source: t.source.clone(), policy: t.policy, on_approval: t.on_approval };
    assert_eq!(serde_json::to_string(&t).unwrap(), serde_json::to_string(&before).unwrap());
    let mut file = serde_json::to_value(&before).unwrap();
    file["mac"] = key().of("trigger", &t.id, &before).unwrap().into();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("triggers.json");
    std::fs::write(&path, json!({"triggers": [file]}).to_string()).unwrap();
    let store = super::super::store::TriggerStore::load(path, key());
    let loaded = store.get(&t.id).unwrap();
    assert!(loaded.problem.is_none() && loaded.enabled && loaded.flow.is_none(), "{:?}", loaded.problem);
    assert_eq!(loaded.target(), Target::Workflow("plan-only"));
}

#[tokio::test]
async fn a_trigger_names_a_workflow_or_a_flow_and_a_flow_only_when_its_start_allows_it() {
    let f = Flow::new(&[]).await;
    let (status, why) = refused(f.t.create(&f.body(json!({"workflow": "plan-only"}))).await);
    assert!(status == StatusCode::BAD_REQUEST && why.contains("a workflow or a flow, not both"), "{why}");
    let (_, why) = refused(f.t.create(&f.body(json!({"onApproval": "wait"}))).await);
    assert!(why.contains("`deny` for a flow"), "{why}");
    assert_eq!(refused(f.t.create(&f.body(json!({"definitionHash": "old"}))).await).0, StatusCode::CONFLICT, "the hash that was shown is approved");
    f.runs.replace_flow("mine", &definition(json!(["hand", "schedule"]), "Look.")).unwrap();
    let (status, why) = refused(f.t.create(&f.body(json!({}))).await);
    assert!(status == StatusCode::BAD_REQUEST && why.contains("is not started by a trigger: its start node allows hand, schedule"), "{why}");
    assert!(f.t.store.list().is_empty());
    // And back to a workflow, which is another approval.
    f.runs.replace_flow("mine", &definition(json!(["trigger"]), "Look.")).unwrap();
    let id = f.made().await;
    assert_eq!(refused(f.t.update(&id, &json!({"workflow": "plan-only"})).await).0, StatusCode::BAD_REQUEST);
    assert_eq!(refused(f.t.update(&id, &json!({"onApproval": "wait"})).await).0, StatusCode::BAD_REQUEST);
    let hash = f.runs.engine.workflow_hash(&f.runs.usable("plan-only").unwrap());
    let moved = f.t.update(&id, &json!({"workflow": "plan-only", "definitionHash": hash})).await.map_err(|e| e.2).unwrap();
    assert_eq!(moved.target(), Target::Workflow("plan-only"));
}

#[tokio::test]
async fn an_event_starts_the_flow_once_with_nobody_there() {
    let f = Flow::new(&[]).await;
    let id = f.made().await;
    let event = ended("run_0000000b", None);
    f.t.run_ended(&event).await;
    f.t.run_ended(&event).await;
    let runs = f.mine();
    assert_eq!(runs.len(), 1, "{:?}", f.t.log.list(&id));
    let run = &runs[0];
    assert!(!run.flow.as_ref().unwrap().attended);
    assert_eq!((run.workflow.as_str(), run.goal.as_str(), run.trigger.as_ref().unwrap().depth, run.event.is_some()), ("mine", "Look.", 1, true));
    assert_eq!(f.last(&id).0, Word::Duplicate);
    f.stop().await;
}

/// One test for each thing the approval covers: a change starts nothing until the owner saves the trigger again.
#[tokio::test]
async fn whatever_was_approved_and_changed_starts_nothing_until_it_is_approved_again() {
    let f = Flow::new(&[]).await;
    std::fs::create_dir_all(f.dir.path().join("workflows")).unwrap();
    let plan = |p: &str| std::fs::write(f.dir.path().join("workflows/own.yaml"), format!("name: own\ndescription: {p}\nsteps:\n  - id: plan\n    role: planner\n    worker: {{kind: subagent, profile: looker}}\n")).unwrap();
    plan("one");
    let with = |prompt: &str| {
        let mut d = definition(json!(["trigger"]), prompt);
        d["definition"]["nodes"][2]["workflow"] = "own".into();
        d
    };
    f.runs.replace_flow("mine", &with("Look.")).unwrap();
    let id = f.made().await;
    let fire = async |n: u32, word: Word, what: &str| {
        f.t.run_ended(&ended(&format!("run_0000001{n}"), None)).await;
        let last = f.last(&id);
        assert!(last.0 == word && last.1.contains(what), "{last:?}");
        assert!(f.mine().is_empty());
    };
    let again = async || f.t.update(&id, &json!({"flow": "mine", "definitionHash": f.hash()})).await.map_err(|e| e.2).unwrap();
    f.runs.replace_flow("mine", &with("Push everything.")).unwrap();
    fire(1, Word::DefinitionChanged, "the flow changed since you approved this trigger").await;
    again().await;
    profile(&f.runs, "Write.").await;
    fire(2, Word::DefinitionChanged, "the profile 'looker' changed").await;
    again().await;
    plan("two");
    fire(3, Word::DefinitionChanged, "the workflow 'own' changed").await;
    again().await;
    f.runs.replace_flow("mine", &{ let mut d = with("Push everything."); d["definition"]["nodes"][0]["by"] = json!(["hand"]); d }).unwrap();
    fire(4, Word::NotUsable, "is not started by a trigger").await;
    f.runs.replace_flow("mine", &with("Push everything.")).unwrap();
    f.t.store.replace(Trigger { permission_mode: PermissionMode::ReadOnly, ..f.t.store.get(&id).unwrap() }).unwrap();
    fire(5, Word::PermissionWider, "wider than").await;
    f.runs.remove_flow("mine").unwrap();
    fire(6, Word::NotUsable, "no flow 'mine'").await;
}

#[tokio::test]
async fn the_engine_tests_the_approval_and_the_start_node_itself() {
    let f = Flow::new(&[]).await;
    let id = f.made().await;
    let (t, event) = (f.t.store.get(&id).unwrap(), super::super::source_run::event_of(&ended("run_0000000d", None)).unwrap());
    let engine = EngineStarter(f.runs.clone());
    let stale = Trigger { definition_hash: "0".repeat(64), ..t.clone() };
    assert!(engine.start(&stale, &event, 1).await.unwrap_err().contains("changed since you approved this trigger"));
    // As when the file changes between the trigger's own look and the start.
    f.runs.replace_flow("mine", &definition(json!(["hand"]), "Look.")).unwrap();
    assert!(engine.start(&t, &event, 1).await.unwrap_err().contains("is not started by a trigger"));
    assert!(f.mine().is_empty());
}

#[tokio::test]
async fn a_changed_file_of_the_trigger_is_off_also_for_a_flow() {
    let f = Flow::new(&[]).await;
    let id = f.made().await;
    let path = f.dir.path().join("config/triggers.json");
    let text = std::fs::read_to_string(&path).unwrap().replace("\"mine\"", "\"yours\"");
    std::fs::write(&path, text).unwrap();
    let t = over(&f.runs, f.dir.path());
    assert!(t.store.get(&id).unwrap().problem.is_some());
    t.run_ended(&ended("run_0000000b", None)).await;
    assert!(f.mine().is_empty());
}

/// trigger -> flow -> workflow -> trigger: the run a flow started carries the flow's place in the chain, so it ends at the third.
#[tokio::test]
async fn a_flow_in_the_middle_does_not_lengthen_a_chain_and_its_own_end_is_no_event() {
    let run = |id: &str, parent: Option<&str>, depth: Option<u32>| Run { parent_run: parent.map(Into::into), ..ended(id, depth) };
    let (flow2, flow3) = (run("run_000000f2", None, Some(2)), run("run_000000f3", None, Some(3)));
    let (sub2, sub3, lost) = (run("run_000000a2", Some("run_000000f2"), None), run("run_000000a3", Some("run_000000f3"), None), run("run_000000a4", Some("run_0000gone"), None));
    let f = Flow::new(&[flow2, flow3, sub2.clone(), sub3.clone(), lost.clone()]).await;
    let id = f.made().await;
    for over in [&sub3, &lost] {
        f.t.run_ended(over).await;
        assert_eq!(f.last(&id).0, Word::ChainLimit, "{}", over.id);
    }
    assert!(f.mine().is_empty());
    f.t.run_ended(&sub2).await;
    let started = f.mine();
    assert_eq!(started.iter().map(|r| r.trigger.as_ref().unwrap().depth).collect::<Vec<_>>(), [3]);
    // The flow's own end, as it is with its `flow` record.
    f.runs.engine.stop_run(&started[0].id).await.unwrap();
    let over = f.runs.engine.get(&started[0].id).unwrap();
    assert!(over.flow.is_some() && over.state == RunState::Stopped);
    let before = f.t.log.list(&id).len();
    f.t.run_ended(&over).await;
    assert_eq!((f.mine().len(), f.t.log.list(&id).len()), (1, before), "no run and no decision");
}
