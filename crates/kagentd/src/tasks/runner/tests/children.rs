//! The policy of a task and the cards of the subagents it started (agents.md section 2c): with the fake, and with the real agent on
//! a scripted model (a subagent that asks while the task waits for it, and one that asks after the task's turn has ended).

use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Role, ToolCall};
use kagent_core::session::SessionStore;
use kagent_core::tool::{CallAssessment, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use kagent_core::tools::agents::AgentAccess;
use kagent_core::tools::workflow::WorkflowAccess;
use kagent_core::workflow::checks::{ApprovalStore, SandboxMode};
use kagent_core::workflow::{roles, shipped, Engine, Kind};
use serde_json::Value;
use tokio::sync::mpsc;

use super::*;

const DENIED: &str = "deny req-1 unattended task: this needs approval on the desktop";

/// The next card comes from `child`, whose parents are `parents` (child, parent).
fn from_child(r: &Rig, child: &str, parents: &[(&str, &str)]) {
    r.fake.raise("shell", "subagent \"clean\": rm -rf ~/backups/old");
    *r.fake.card_from.lock().unwrap() = Some(child.into());
    *r.fake.parents.lock().unwrap() = parents.iter().map(|(c, p)| (c.to_string(), p.to_string())).collect();
}

/// Run `task` until it waits with its card open, then let the owner answer it. Whether anything was denied.
async fn left_to_the_owner(r: &Rig, task: &Task) -> bool {
    let (runner, task) = (r.runner.clone(), claimed(r, task));
    let run = tokio::spawn(async move { runner.run(&task, LONG).await });
    tokio::time::timeout(Duration::from_secs(5), async {
        while r.fake.waiting.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the run waits with the card open");
    // The card was sent before the run waited, so it was read by now or is read at the end of the turn: both would log the denial.
    r.fake.owner_answers();
    tokio::time::timeout(Duration::from_secs(5), run).await.unwrap().unwrap();
    r.fake.log().iter().any(|line| line.starts_with("deny "))
}

#[tokio::test]
async fn a_child_of_a_deny_task_has_its_card_denied_and_listed() {
    // A subagent of the run, and one below it.
    for (child, parents) in [("kid", vec![("kid", "sess1")]), ("grandkid", vec![("grandkid", "kid"), ("kid", "sess1")])] {
        let r = rig();
        let t = add(&r, json!({"title": "Backups", "what": "delete the old backups", "kind": "agent", "onApproval": "deny"}));
        r.fake.say(TurnStatus::Completed, "I could not delete the backups.");
        from_child(&r, child, &parents);
        tokio::time::timeout(Duration::from_secs(5), r.runner.run(&claimed(&r, &t), LONG)).await.expect("the card is answered, so the run ends");
        assert!(r.fake.log().iter().any(|line| line == DENIED), "{child}: {:?}", r.fake.log());
        let after = r.store.get(&t.id).unwrap();
        assert_eq!(after.last_result.as_deref(), Some("I could not delete the backups.\n\nSkipped, they need approval on the desktop:\n- shell: subagent \"clean\": rm -rf ~/backups/old"), "{child}");
    }
}

#[tokio::test]
async fn a_child_of_a_wait_task_keeps_its_card() {
    let r = rig();
    let t = add(&r, json!({"what": "delete the old backups", "kind": "agent", "onApproval": "wait"}));
    r.fake.say(TurnStatus::Completed, "NOTHING");
    from_child(&r, "kid", &[("kid", "sess1")]);
    assert!(!left_to_the_owner(&r, &t).await, "{:?}", r.fake.log());
    assert_eq!(r.store.get(&t.id).unwrap().last_result.as_deref(), Some(""));
}

#[tokio::test]
async fn a_deny_task_leaves_the_cards_of_other_conversations() {
    // A subagent of a chat, a chat, and a record that names itself its parent (it must not hang the run).
    for (session, parents) in [("kid", vec![("kid", "chat")]), ("chat", vec![]), ("loop", vec![("loop", "loop")])] {
        let r = rig();
        let t = add(&r, json!({"what": "check", "kind": "agent", "onApproval": "deny"}));
        r.fake.say(TurnStatus::Completed, "NOTHING");
        from_child(&r, session, &parents);
        assert!(!left_to_the_owner(&r, &t).await, "{session}: {:?}", r.fake.log());
    }
}

#[tokio::test]
async fn a_card_the_runner_missed_is_denied_when_it_catches_up() {
    // The run's own card, and a subagent's: more events than the channel holds push it out before the runner reads it.
    for child in ["sess1", "kid"] {
        let r = rig();
        let t = add(&r, json!({"what": "delete the old backups", "kind": "agent", "onApproval": "deny"}));
        r.fake.say(TurnStatus::Completed, "I could not.");
        from_child(&r, child, &[("kid", "sess1")]);
        r.fake.flood.store(true, Ordering::SeqCst);
        tokio::time::timeout(Duration::from_secs(5), r.runner.run(&claimed(&r, &t), LONG)).await.expect("the missed card is answered, so the run ends");
        assert_eq!(r.fake.log().iter().filter(|line| *line == DENIED).count(), 1, "{child}: {:?}", r.fake.log());
        assert!(r.store.get(&t.id).unwrap().last_result.unwrap().ends_with("- shell: subagent \"clean\": rm -rf ~/backups/old"));
    }
    // A `wait` task that missed it leaves it to the owner.
    let r = rig();
    let t = add(&r, json!({"what": "delete the old backups", "kind": "agent", "onApproval": "wait"}));
    r.fake.say(TurnStatus::Completed, "NOTHING");
    from_child(&r, "sess1", &[]);
    r.fake.flood.store(true, Ordering::SeqCst);
    assert!(!left_to_the_owner(&r, &t).await, "{:?}", r.fake.log());
}

// ------------------------------------------------------------------ the real agent

/// A destructive tool, so it asks in every mode; it counts its runs.
struct Change(ToolContract, Arc<AtomicUsize>);

#[async_trait]
impl Tool for Change {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    fn assess(&self, _: &Value) -> CallAssessment {
        CallAssessment { destructive: true, ..CallAssessment::from_contract(&self.0, "change it".into(), "change".into()) }
    }
    async fn call(&self, _: Value, _: ToolContext) -> anyhow::Result<ToolOutput> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("changed"))
    }
}

/// What the task starts.
#[derive(Clone, Copy, PartialEq)]
enum Starts {
    /// A subagent whose answer it waits for.
    Awaited,
    /// A subagent in the background.
    Left,
    /// A workflow run: its first worker is the one that asks.
    Workflow,
}

/// The task starts something and ends; what it started waits for `go` and then calls `change`.
struct Scripted {
    starts: Starts,
    project: String,
    go: Arc<Notify>,
    /// What the subagent was told about its call.
    told: Arc<Mutex<Option<String>>>,
}

#[async_trait]
impl ModelClient for Scripted {
    async fn complete(&self, r: ModelRequest, deltas: mpsc::UnboundedSender<ModelDelta>, _: CancellationToken) -> anyhow::Result<ModelResponse> {
        let call = |name: &str, input: Value| ModelResponse { tool_calls: vec![ToolCall { id: format!("call_{name}"), name: name.into(), input }], ..Default::default() };
        // Streamed too, as a real model does: the runner takes the answer of the turn from what it streamed.
        let say = |text: &str| {
            let _ = deltas.send(ModelDelta::Text(text.into()));
            ModelResponse { text: text.into(), ..Default::default() }
        };
        let answered = r.messages.iter().rev().find(|m| m.role == Role::Tool).map(|m| m.content.clone());
        Ok(match (r.system.contains("You are a subagent."), answered) {
            (false, None) if self.starts == Starts::Workflow => call("workflow_run", json!({"workflow": "implement-review", "goal": "clean up", "project": self.project})),
            (false, None) => call("agent_run", json!({"description": "clean", "prompt": "clean up", "done_when": ["it is clean"], "checks": ["ls: 0 files"], "background": self.starts == Starts::Left})),
            (false, Some(_)) => say("the report"),
            (true, None) => {
                self.go.notified().await;
                call("change", json!({}))
            }
            (true, Some(told)) => {
                *self.told.lock().unwrap() = Some(told);
                say("it was refused")
            }
        })
    }
}

/// One run of a `deny` task on the real agent: what its result says, what the subagent was told, and how often `change` ran.
async fn real_run(starts: Starts) -> (String, String, usize) {
    let dir = tempfile::tempdir().unwrap();
    let (events, _receiver) = broadcast::channel(1024);
    let (go, told, ran) = (Arc::new(Notify::new()), Arc::new(Mutex::new(None)), Arc::new(AtomicUsize::new(0)));
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = std::fs::canonicalize(&project).unwrap().to_string_lossy().to_string();
    let (access, workflows) = (AgentAccess::default(), WorkflowAccess::default());
    let mut tools = ToolRegistry::new();
    access.register(&mut tools);
    workflows.register(&mut tools);
    tools.register(Arc::new(Change(ToolContract::read_only("change", "Change something.", json!({"type": "object", "properties": {}})).mutating(SideEffect::Workspace, Risk::Medium), ran.clone())));
    let cfg = AgentConfig { model_ref: "fake::test".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 6, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(Scripted { starts, project: project.clone(), go: go.clone(), told: told.clone() }),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(120)),
        store: SessionStore::new(dir.path().join("sessions")).unwrap(),
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    access.attach(&agent);
    let known = |_: Kind, name: &str| roles::profile(name).is_some();
    let engine = Engine::new(agent.clone(), dir.path().join("runs"), Arc::new(roles::profile), Arc::new(move |name: &str| shipped::all(&known).into_iter().find(|d| d.name == name).ok_or_else(|| "unknown".to_string())));
    // The project is set to Not sandboxed: `change` is no tool of a sandboxed worker (workflows.md section 29.12).
    let approvals = ApprovalStore::new(dir.path().join("approvals.json"));
    approvals.set_policy(&project, SandboxMode::Unsandboxed, &[], &[], chrono::Utc::now()).unwrap();
    engine.set_approvals(Arc::new(approvals));
    workflows.attach(&engine);
    let store = TaskStore::load(&dir.path().join("tasks"), events.clone(), TasksSection::default());
    let runner = Runner { store: store.clone(), runner: Arc::new(AgentRunner { agent, runs: Some(engine), keeper: None, events }), deliver: Arc::new(Recorder::default()), now: Arc::new(now), checks: None, workflows: None, self_job: None };
    let task = store.add(TaskInput::parse(json!({"what": "clean up", "kind": "agent", "onApproval": "deny"})).unwrap(), now()).unwrap();
    store.request_run(&task.id).unwrap();
    let claimed = store.claim(now(), 2).remove(0);
    if starts == Starts::Awaited {
        go.notify_one();
    }
    tokio::time::timeout(Duration::from_secs(20), runner.run(&claimed, LONG)).await.expect("the run ends");
    if starts != Starts::Awaited {
        // The task's turn is over and recorded; only now the subagent or the worker asks.
        go.notify_one();
    }
    tokio::time::timeout(Duration::from_secs(20), async {
        while told.lock().unwrap().is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the subagent's card was answered");
    let said = told.lock().unwrap().clone().unwrap();
    (store.get(&task.id).unwrap().last_result.unwrap_or_default(), said, ran.load(Ordering::SeqCst))
}

#[tokio::test]
async fn the_real_agents_subagent_is_denied_while_the_task_waits_for_it() {
    let (result, told, ran) = real_run(Starts::Awaited).await;
    assert!(told.contains(NEEDS_APPROVAL), "{told}");
    assert_eq!(ran, 0, "the tool never ran");
    assert!(result.starts_with("the report\n\nSkipped, they need approval on the desktop:\n- change: subagent \"clean\": "), "{result}");
}

#[tokio::test]
async fn a_subagent_left_running_stays_denied_after_the_tasks_turn() {
    let (result, told, ran) = real_run(Starts::Left).await;
    assert!(told.contains(NEEDS_APPROVAL), "{told}");
    assert_eq!(ran, 0, "the tool never ran");
    assert_eq!(result, "the report", "it was recorded before the subagent asked");
}

#[tokio::test]
async fn a_worker_of_a_workflow_a_deny_task_started_is_denied() {
    // In `full` the task starts the workflow without a card; its workers' cards are the task's too.
    let (result, told, ran) = real_run(Starts::Workflow).await;
    assert!(told.contains(NEEDS_APPROVAL), "{told}");
    assert_eq!(ran, 0, "the tool never ran");
    assert_eq!(result, "the report");
}
