//! The rig of the workflow tests: a model scripted per job (by the description of the worker's job), the engine on a real
//! agent and session store in a temporary folder, and helpers that wait for what a run does.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use kagent_core::agent::children::{ChildStatus, Profile};
use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Role, ToolCall};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use kagent_core::tools::agents::AgentAccess;
use kagent_core::tools::workflow::WorkflowAccess;
use kagent_core::workflow::{roles, shipped, Definition, Engine, Run, RunState, StartRequest, Task, TaskState};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, Notify};
use tokio_util::sync::CancellationToken;

use super::common::{self, ProbeTool, Spans};

#[derive(Clone)]
pub enum Step {
    Say(ModelResponse),
    /// Wait until released (or the turn is cancelled), then answer.
    Gate(Arc<Notify>, ModelResponse),
    Hold,
    Fail(String),
}

pub fn say(text: &str) -> Step {
    Step::Say(ModelResponse { text: text.into(), ..Default::default() })
}

pub fn tool(name: &str, input: Value) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: format!("call_{name}"), name: name.into(), input }], ..Default::default() }
}

/// A step whose answer reports these tokens (and a cost, when given): what the provider's usage would say.
pub fn with_usage(step: Step, input: u64, output: u64, cost: Option<f64>) -> Step {
    match step {
        Step::Say(mut r) => {
            r.usage = kagent_core::protocol::Usage { input_tokens: input, output_tokens: output, cost, ..Default::default() };
            Step::Say(r)
        }
        Step::Gate(release, mut r) => {
            r.usage = kagent_core::protocol::Usage { input_tokens: input, output_tokens: output, cost, ..Default::default() };
            Step::Gate(release, r)
        }
        other => other,
    }
}

pub fn gate(release: &Arc<Notify>, text: &str) -> Step {
    Step::Gate(release.clone(), ModelResponse { text: text.into(), ..Default::default() })
}

pub fn gate_tool(release: &Arc<Notify>, name: &str) -> Step {
    Step::Gate(release.clone(), tool(name, json!({})))
}

pub fn call(name: &str) -> Step {
    Step::Say(tool(name, json!({})))
}

pub fn fail(why: &str) -> Step {
    Step::Fail(why.into())
}

/// A plan block. `tasks`: (id, depends_on, files). Each task's write-set is its files, or the whole folder (`**`) without them: a
/// definition without `write_set: required` ignores it (workflows.md section 25.6).
pub fn plan(tasks: &[(&str, &[&str], &[&str])]) -> Step {
    let items: Vec<Value> = tasks
        .iter()
        .map(|(id, deps, files)| json!({"id": id, "title": format!("Title {id}"), "description": format!("do {id}"), "done_when": [format!("{id} works")], "depends_on": deps, "files": files, "may_change": if files.is_empty() { vec!["**"] } else { files.to_vec() }}))
        .collect();
    say(&format!("Here is the plan.\n```json\n{}\n```", json!({"summary": "the summary", "tasks": items})))
}

/// The reviewer's three axes (workflows.md section 27.3), each with a why that names something.
pub fn axes() -> serde_json::Value {
    json!({"risk": {"level": "low", "why": "only the task's own files change"}, "impact": {"level": "low", "why": "no caller outside the task is touched"}, "attention": {"level": "medium", "why": "the new branch in the loop needs a test"}})
}

/// A review with no finding: the engine passes it.
pub fn pass() -> Step {
    say(&format!("Looks good.\n```json\n{}\n```", json!({"axes": axes(), "findings": []})))
}

/// A review with one `must` and one `should` finding.
pub fn changes(what: &str) -> Step {
    say(&format!("```json\n{}\n```", json!({"axes": axes(), "findings": [{"severity": "must", "file": "a.rs", "line": 3, "what": what, "why": "because"}, {"severity": "should", "file": "b.rs", "what": "a nit"}]})))
}

/// An implementer's report that answers finding `id` as fixed (workflows.md section 27.2).
pub fn fixed(report: &str, id: &str) -> Step {
    say(&format!("{report}\n{id}: fixed - changed what the finding names"))
}

#[derive(Debug, Clone)]
pub struct Seen {
    pub tag: String,
    pub model: String,
    pub system: String,
    pub users: Vec<String>,
    pub n_messages: usize,
    pub tools: Vec<String>,
    /// The JSON schema the request holds the answer to, when it does.
    pub schema: Option<serde_json::Value>,
}

#[derive(Clone, Default)]
pub struct RoleModel {
    queue: Arc<Mutex<HashMap<String, VecDeque<Step>>>>,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

fn tag_of(request: &ModelRequest) -> String {
    request.system.split_once("You are a subagent. ").and_then(|(_, rest)| rest.split_once(". End with a complete final answer")).map_or_else(|| "parent".to_string(), |(tag, _)| tag.to_string())
}

impl RoleModel {
    pub fn script(&self, tag: &str, steps: Vec<Step>) {
        self.queue.lock().unwrap().insert(tag.to_string(), steps.into());
    }

    pub fn of(&self, tag: &str) -> Vec<Seen> {
        self.seen.lock().unwrap().iter().filter(|s| s.tag == tag).cloned().collect()
    }

    pub fn tags(&self) -> Vec<String> {
        let mut t: Vec<String> = self.seen.lock().unwrap().iter().map(|s| s.tag.clone()).collect();
        t.dedup();
        t
    }

    pub fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

#[async_trait]
impl ModelClient for RoleModel {
    async fn complete(&self, request: ModelRequest, deltas: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        let tag = tag_of(&request);
        // The step is taken before the request is recorded: a request that was seen has taken its step.
        // A script of `<tag>@<model ref>` is for the worker that runs that model, else the one of the tag (comparisons: one task, many models).
        let step = {
            let mut queue = self.queue.lock().unwrap();
            let own = format!("{tag}@{}", request.model_ref);
            match queue.get_mut(&own).and_then(|s| s.pop_front()) {
                Some(step) => Some(step),
                None => queue.get_mut(&tag).and_then(|s| s.pop_front()),
            }
        };
        self.seen.lock().unwrap().push(Seen {
            tag: tag.clone(),
            model: request.model_ref.clone(),
            system: request.system.clone(),
            users: request.messages.iter().filter(|m| m.role == Role::User).map(|m| m.content.clone()).collect(),
            n_messages: request.messages.len(),
            tools: request.tools.iter().map(|t| t.name.clone()).collect(),
            schema: request.options.response_schema.clone(),
        });
        let _ = deltas.send(ModelDelta::Text(format!("request of {tag}")));
        match step {
            Some(Step::Say(r)) => Ok(r),
            Some(Step::Gate(release, r)) => tokio::select! {
                _ = release.notified() => Ok(r),
                _ = cancel.cancelled() => Err(anyhow::anyhow!("cancelled")),
            },
            Some(Step::Hold) => {
                cancel.cancelled().await;
                Err(anyhow::anyhow!("cancelled"))
            }
            Some(Step::Fail(why)) => Err(anyhow::anyhow!(why)),
            None => Ok(ModelResponse { text: format!("no step left for {tag}"), ..Default::default() }),
        }
    }
}

pub struct Wf {
    pub engine: Arc<Engine>,
    pub agent: Arc<Agent>,
    pub model: RoleModel,
    pub store: SessionStore,
    pub dir: tempfile::TempDir,
    pub project: std::path::PathBuf,
    pub defs: Arc<Mutex<HashMap<String, String>>>,
    pub events: Arc<Mutex<Vec<AgentEvent>>>,
    pub spans: Arc<Mutex<Spans>>,
    pub waccess: WorkflowAccess,
    /// The engine's clock (2030-01-01 10:00 UTC); a test moves it (`at`).
    pub clock: Arc<Mutex<chrono::DateTime<chrono::Utc>>>,
}

/// The daemon's key for the signature of a run's pins (the same on "another day": a second engine over the same folder).
pub const PIN_KEY: &[u8] = b"the key of this test daemon";

pub fn lookup_profile(name: &str) -> Option<Profile> {
    // A name that starts with `custom-` is an owner's profile (an implementer with a model of its own): a worker the owner configured.
    if name.starts_with("custom-") {
        return roles::profile("implementer").map(|p| Profile { name: name.into(), model: format!("ownprov::{name}-own"), ..p });
    }
    roles::profile(name).or_else(|| Profile::builtin(name))
}

/// A subagent profile the engine knows, or a coder profile of the fake launchers (`coder.rs`: `claude-plan` and `claude-edit`; the team's
/// `team_rig.rs` adds `codex-plan` and `codex-edit`).
pub fn known_profile(kind: kagent_core::workflow::Kind, name: &str) -> bool {
    match kind {
        kagent_core::workflow::Kind::Subagent => lookup_profile(name).is_some(),
        kagent_core::workflow::Kind::Coder => matches!(name, "claude-plan" | "claude-edit" | "codex-plan" | "codex-edit"),
    }
}

pub fn definitions(extra: Arc<Mutex<HashMap<String, String>>>) -> kagent_core::workflow::DefinitionLookup {
    Arc::new(move |name: &str| {
        if let Some(text) = extra.lock().unwrap().get(name) {
            return Definition::parse(text, name, &known_profile);
        }
        shipped::all(&known_profile).into_iter().find(|d| d.name == name).ok_or_else(|| format!("no workflow '{name}'"))
    })
}

pub async fn wf() -> Wf {
    wf_with(true).await
}

/// The rig; `approvals`: with the rig's approvals store (the project set to Not sandboxed), or none at all.
pub async fn wf_with(approvals: bool) -> Wf {
    wf_extra(approvals, super::protect_tools::Extra::default()).await
}

/// The rig with `extra`.
pub async fn wf_extra(approvals: bool, extra: super::protect_tools::Extra) -> Wf {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let (etx, erx) = broadcast::channel(8192);
    let spans = Arc::new(Mutex::new(Spans::default()));
    let access = AgentAccess::default();
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ProbeTool::ro("probe_a", &spans)));
    tools.register(Arc::new(ProbeTool::mut_("probe_c", &spans)));
    tools.register(Arc::new(common::WideProbe(ProbeTool::mut_("probe_wide", &spans))));
    // Stand-ins of the file tool and the shell, for the write-set's guard (workflows.md section 25.6): they record, they write nothing.
    tools.register(Arc::new(ProbeTool::mut_("write_file", &spans)));
    // A tool a flow may call that changes something, and one whose result is somebody else's words (flows.md section 3.5).
    tools.register(Arc::new(ProbeTool::mut_("notify", &spans)));
    // One that asks every time without `full_asks`, as the real one of that name.
    let mut change = ProbeTool::mut_("calendar_change", &spans);
    change.contract.always_ask = true;
    tools.register(Arc::new(change));
    tools.register(Arc::new(common::SaysTool::new("process_list", super::flow_calls::HOSTILE)));
    if extra.real_shell {
        tools.register(Arc::new(kagent_core::tools::shell::Shell::new()));
    } else {
        tools.register(Arc::new(ProbeTool::mut_("shell", &spans)));
    }
    let services = (extra.hook_input.is_some() || extra.redactor).then(|| {
        let journal = Arc::new(kagent_core::journal::ChangeJournal::new(dir.path().join("changes")).unwrap());
        let services = kagent_core::tool::ToolServices::new(journal, Arc::new(kagent_core::tools::privop::PrivClient::with_path("/nonexistent/kagent-priv")));
        if let Some(input) = extra.hook_input {
            *services.hooks.write().unwrap() = Some(Arc::new(super::protect_tools::PutIn(input)));
        }
        if extra.redactor {
            *services.redact.write().unwrap() = Some(Arc::new(|text: &str| text.to_string()));
        }
        Arc::new(services)
    });
    access.register(&mut tools);
    let waccess = WorkflowAccess::default();
    waccess.register(&mut tools);
    let model = RoleModel::default();
    let mut cfg = common::config();
    cfg.system_prompt = "BASE PROMPT.".into();
    let agent = Agent::new(AgentDeps {
        services,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(120)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    access.attach(&agent);
    let defs = Arc::new(Mutex::new(HashMap::new()));
    let engine = Engine::new(agent.clone(), dir.path().join("runs"), Arc::new(lookup_profile), definitions(defs.clone()));
    waccess.attach(&engine);
    engine.set_pin_key(PIN_KEY.to_vec());
    let clock = Arc::new(Mutex::new(chrono::DateTime::parse_from_rfc3339("2030-01-01T10:00:00Z").unwrap().with_timezone(&chrono::Utc)));
    {
        let c = clock.clone();
        engine.set_clock(Arc::new(move || *c.lock().unwrap()));
    }
    // The reviewer's diff is not under test here: git is not needed.
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    let events = Arc::new(Mutex::new(Vec::new()));
    {
        let (log, mut rx) = (events.clone(), erx);
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => log.lock().unwrap().push(ev),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
    }
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    // The rig's project is set to Not sandboxed: its workers call stand-in tools (the probes) that no worker of a sandboxed project has
    // (workflows.md section 29.12). The tests of the sandbox and of the checks set a store of their own.
    if approvals {
        let store = kagent_core::workflow::checks::ApprovalStore::new(dir.path().join("config/rig-approvals.json"));
        let canonical = std::fs::canonicalize(&project).unwrap().to_string_lossy().to_string();
        store.set_policy(&canonical, kagent_core::workflow::checks::SandboxMode::Unsandboxed, &[], &[], chrono::Utc::now()).unwrap();
        engine.set_approvals(Arc::new(store));
    }
    Wf { engine, agent, model, store, dir, project, defs, events, spans, waccess, clock }
}

impl Wf {
    /// The engine's clock goes to `hh:mm:ss` of 2030-01-01 (UTC).
    pub fn at(&self, hms: &str) {
        *self.clock.lock().unwrap() = chrono::DateTime::parse_from_rfc3339(&format!("2030-01-01T{hms}Z")).unwrap().with_timezone(&chrono::Utc);
    }

    pub async fn start(&self, workflow: &str, goal: &str) -> Run {
        self.start_with(workflow, goal, None).await
    }

    pub async fn start_with(&self, workflow: &str, goal: &str, origin: Option<&str>) -> Run {
        self.engine
            .start_run(StartRequest { workflow: workflow.into(), project: self.project.to_string_lossy().to_string(), goal: goal.into(), origin_session: origin.map(str::to_string), ticket: None, models: HashMap::new(), schedule: None, attended: true, desk: false, trigger: None, event: None })
            .await
            .unwrap()
    }

    pub fn run(&self, id: &str) -> Run {
        self.engine.get(id).unwrap()
    }

    pub fn task(&self, id: &str, task: &str) -> Task {
        self.run(id).task(task).unwrap().clone()
    }

    pub async fn until_state(&self, id: &str, state: RunState) -> Run {
        let now = || {
            let r = self.run(id);
            format!("run {id} is {state:?} (at the deadline {:?}: {}; tasks {:?})", r.state, r.reason, r.tasks.iter().map(|t| (t.id.as_str(), t.state, t.error.as_str())).collect::<Vec<_>>())
        };
        until_said(10, now, || self.run(id).state == state).await;
        self.run(id)
    }

    pub async fn until_task(&self, id: &str, task: &str, state: TaskState) -> Task {
        let now = || format!("task {task} is {state:?} (at the deadline {:?})", self.run(id).task(task).map(|t| (t.state, t.error.clone())));
        until_said(10, now, || self.run(id).task(task).is_some_and(|t| t.state == state)).await;
        self.task(id, task)
    }

    /// The workers of the run's session, in the order they started.
    pub fn workers(&self, id: &str) -> Vec<kagent_core::agent::children::ChildView> {
        self.agent.children_of(&self.run(id).run_session)
    }

    /// Workers said running. A worker is running from the moment it is admitted, before its turn asks the model: on a loaded
    /// machine a test that stops it at once stops one that never asked (see `until_asked`).
    pub fn running_workers(&self, id: &str) -> usize {
        self.workers(id).iter().filter(|c| c.status == ChildStatus::Running).count()
    }

    /// `n` requests of `tag` were made and `running` workers of the run are running. A test that stops a worker and then counts
    /// the requests, or relies on the step the worker took (a `Hold` the next worker must not get), waits for this.
    pub async fn until_asked(&self, id: &str, tag: &str, n: usize, running: usize) {
        until(10, &format!("{n} request(s) of {tag} with {running} worker(s) running"), || self.model.of(tag).len() == n && self.running_workers(id) == running).await;
    }

    pub fn session_of(&self, id: &str, task: &str, role: &str) -> String {
        self.run(id).task(task).unwrap().workers.iter().rev().find(|w| w.role == role).unwrap().session.clone()
    }

    pub fn updates(&self, id: &str) -> usize {
        self.events.lock().unwrap().iter().filter(|e| matches!(e, AgentEvent::RunUpdated { run_id, .. } if run_id == id)).count()
    }

    pub fn notices(&self) -> Vec<String> {
        self.events.lock().unwrap().iter().filter_map(|e| if let AgentEvent::Notice { text, .. } = e { Some(text.clone()) } else { None }).collect()
    }
}

pub async fn until(secs: u64, what: &str, pred: impl FnMut() -> bool) {
    until_said(secs, || what.to_string(), pred).await;
}

/// `until`, with the message made at the deadline: it names what the test found then, not what it was before the wait.
pub async fn until_said(secs: u64, what: impl Fn() -> String, mut pred: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while !pred() {
        assert!(Instant::now() < end, "deadline: {}", what());
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}
