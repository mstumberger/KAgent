//! Full control (full-control.md section 2.1): a destructive call confined to the
//! conversation's project folder runs without a card in `full`; the same call outside
//! the folder, in another mode, or without a project still asks. The rig is the one of
//! `common/`, with a stand-in for the shell tool that runs nothing.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use kagent_core::agent::{Agent, AgentDeps, SendOutcome, TurnOpts, TurnResult};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};

/// A stand-in for the shell tool: destructive, records the command, runs nothing.
struct ShellProbe {
    contract: ToolContract,
    spans: Arc<Mutex<Vec<String>>>,
}

impl ShellProbe {
    fn new(spans: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            contract: ToolContract::read_only(
                "shell",
                "probe",
                json!({"type": "object", "properties": {"command": {"type": "string"}, "cwd": {"type": "string"}}}),
            )
            .mutating(SideEffect::System, Risk::Medium)
            .destructive(),
            spans,
        }
    }
}

#[async_trait]
impl Tool for ShellProbe {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let command = input.get("command").and_then(Value::as_str).unwrap_or_default().to_string();
        self.spans.lock().unwrap().push(command);
        Ok(ToolOutput::ok("ran"))
    }

    /// The real shell's judgement of the line (an install, a whole-disk search, a destructive part), never its run.
    fn assess(&self, input: &Value) -> kagent_core::tool::CallAssessment {
        kagent_core::tools::shell::Shell::new().assess(input)
    }
}

struct Rig {
    agent: Arc<Agent>,
    store: SessionStore,
    broker: Arc<PermissionBroker>,
    events: broadcast::Receiver<AgentEvent>,
    session: String,
    spans: Arc<Mutex<Vec<String>>>,
    _dir: tempfile::TempDir,
}

/// A session with the probe, a scripted model and `mode`; `project` is the folder the
/// session is attached to (S42), `None` leaves the session without one.
async fn rig(mode: PermissionMode, project: Option<&Path>, responses: Vec<ModelResponse>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let project = project.map(Path::to_path_buf).unwrap_or_else(|| dir.path().join("app"));
    std::fs::create_dir_all(&project).unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, erx) = broadcast::channel(256);
    let spans = Arc::new(Mutex::new(Vec::new()));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ShellProbe::new(spans.clone())));
    let model = common::ScriptedModel::new(responses);
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(mode, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let mut meta = store.meta(&session).await.unwrap();
    meta.project = Some(project.to_string_lossy().to_string());
    store.save_meta(&meta).await.unwrap();
    Rig { broker: agent.broker().clone(), agent, store, events: erx, session, spans, _dir: dir }
}

fn calls(input: Value) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: "c1".into(), name: "shell".into(), input }], ..Default::default() }
}

fn says(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

/// Run one turn and wait for it; also what it emitted.
async fn turn(r: &Rig, text: &str) -> (TurnResult, Vec<AgentEvent>) {
    let mut events = r.events.resubscribe();
    let outcome = r.agent.send_with(&r.session, text.into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
    let result = handle.wait().await;
    let mut emitted = Vec::new();
    while let Ok(ev) = events.try_recv() {
        emitted.push(ev);
    }
    (result, emitted)
}

/// The next approval card, with a deadline.
async fn next_card(events: &mut broadcast::Receiver<AgentEvent>) -> kagent_core::permission::ApprovalRequest {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let AgentEvent::ApprovalRequested(request) = events.recv().await.expect("event channel open") {
                break request;
            }
        }
    })
    .await
    .expect("the card was raised")
}

#[tokio::test]
async fn a_destructive_call_confined_to_the_project_runs_in_full_without_a_card() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Schranz");
    std::fs::create_dir_all(project.join("build-linux")).unwrap();
    let command = format!("cd {}/build-linux && rm -rf * && cmake ..", project.display());
    let r = rig(PermissionMode::Full, Some(&project), vec![calls(json!({"command": command.clone(), "cwd": format!("{}/build-linux", project.display())})), says("done")]).await;
    let (result, emitted) = turn(&r, "rebuild").await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    assert!(!emitted.iter().any(|e| matches!(e, AgentEvent::ApprovalRequested(_))), "no card: {emitted:?}");
    assert_eq!(*r.spans.lock().unwrap(), vec![command], "the build ran");
    assert!(r.broker.pending().is_empty());
}

#[tokio::test]
async fn the_same_call_asks_outside_the_project_in_full() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Schranz");
    std::fs::create_dir_all(&project).unwrap();
    let r = rig(PermissionMode::Full, Some(&project), vec![calls(json!({"command": "rm -rf /tmp/x", "cwd": project.display().to_string()})), says("ok")]).await;
    let mut events = r.events.resubscribe();
    let outcome = r.agent.send_with(&r.session, "clean".into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
    let card = next_card(&mut events).await;
    assert_eq!((card.tool.as_str(), card.destructive), ("shell", true));
    assert!(r.broker.resolve(&card.request_id, kagent_core::permission::ApprovalDecision::Deny { reason: Some("no".into()) }, kagent_core::permission::ApprovalVia::Click));
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    assert!(r.spans.lock().unwrap().is_empty(), "nothing ran");
}

#[tokio::test]
async fn the_same_call_asks_in_ask_mode_even_inside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Schranz");
    std::fs::create_dir_all(&project).unwrap();
    let command = "rm -rf *".to_string();
    let r = rig(PermissionMode::Ask, Some(&project), vec![calls(json!({"command": command, "cwd": project.display().to_string()})), says("ok")]).await;
    let mut events = r.events.resubscribe();
    let outcome = r.agent.send_with(&r.session, "clean".into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
    let card = next_card(&mut events).await;
    assert!(r.broker.resolve(&card.request_id, kagent_core::permission::ApprovalDecision::Deny { reason: Some("no".into()) }, kagent_core::permission::ApprovalVia::Click));
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    assert!(r.spans.lock().unwrap().is_empty(), "nothing ran in ask mode");
}

#[tokio::test]
async fn a_call_without_a_project_asks_in_full() {
    let dir = tempfile::tempdir().unwrap();
    let r = rig(PermissionMode::Full, Some(&dir.path().join("unused")), vec![calls(json!({"command": "rm -rf *"})), says("ok")]).await;
    // Take the project away: the session meta of a conversation started without one.
    let mut meta = r.store.meta(&r.session).await.unwrap();
    meta.project = None;
    r.store.save_meta(&meta).await.unwrap();
    let mut events = r.events.resubscribe();
    let outcome = r.agent.send_with(&r.session, "clean".into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
    let card = next_card(&mut events).await;
    assert_eq!(card.tool.as_str(), "shell");
    assert!(r.broker.resolve(&card.request_id, kagent_core::permission::ApprovalDecision::Deny { reason: None }, kagent_core::permission::ApprovalVia::Click));
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    assert!(r.spans.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_subagent_without_a_project_uses_its_parents_in_full() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Schranz");
    std::fs::create_dir_all(project.join("build-linux")).unwrap();
    let command = "rm -rf *";
    let r = rig(PermissionMode::Full, Some(&project), vec![calls(json!({"command": command, "cwd": format!("{}/build-linux", project.display())})), says("done")]).await;
    // A child session made before the folder was attached: no project of its own, the
    // parent's is the one that counts (full-control.md section 2.1).
    let child = r.store.create("child").await.unwrap().id;
    let mut meta = r.store.meta(&child).await.unwrap();
    meta.project = None;
    meta.parent = Some(r.session.clone());
    r.store.save_meta(&meta).await.unwrap();
    let mut events = r.events.resubscribe();
    let outcome = r.agent.send_with(&child, "clean".into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    let mut emitted = Vec::new();
    while let Ok(ev) = events.try_recv() {
        emitted.push(ev);
    }
    assert!(!emitted.iter().any(|e| matches!(e, AgentEvent::ApprovalRequested(_))), "no card for the child: {emitted:?}");
    assert_eq!(*r.spans.lock().unwrap(), vec![command.to_string()], "the child's build ran");
}

/// Security review 1 of #309 (M1): a confined `rm` chained to an install or to a whole-disk search took the full-control step and
/// ran with no card. `full_asks` wins: the card is raised, it names the install or the search, and it cannot be remembered.
#[tokio::test]
async fn an_install_or_a_whole_disk_search_next_to_a_confined_rm_asks_in_full() {
    for (command, names) in [
        ("rm -rf ./build && flatpak install -y flathub org.x", "installs software (flatpak: flathub, org.x)"),
        ("rm ./a; find / -name x", "searches the whole disk from /"),
        ("rm -rf ./build && pip install --user x", "installs software (pip: x)"),
        ("rm -rf ./build; npm i -g x", "installs software (npm: x)"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Schranz");
        std::fs::create_dir_all(project.join("build")).unwrap();
        let input = json!({"command": command, "cwd": project.display().to_string()});
        let r = rig(PermissionMode::Full, Some(&project), vec![calls(input), says("ok")]).await;
        let mut events = r.events.resubscribe();
        let outcome = r.agent.send_with(&r.session, "go".into(), Via::Text, TurnOpts::default()).await.unwrap();
        let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
        let card = next_card(&mut events).await;
        assert!(card.reason.starts_with(names), "{command}: {}", card.reason);
        assert!(card.reason.contains("; also: deletes ") && card.reason.contains(&project.display().to_string()), "{command}: {}", card.reason);
        assert!(!card.can_remember, "{command}: an install is asked every time");
        assert!(r.broker.resolve(&card.request_id, kagent_core::permission::ApprovalDecision::Deny { reason: Some("no".into()) }, kagent_core::permission::ApprovalVia::Click));
        let result = handle.wait().await;
        assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
        assert!(r.spans.lock().unwrap().is_empty(), "{command}: nothing ran");
    }
}

/// One call in `mode` with the working folder in the project: whether a card was raised (it is denied) or it ran.
async fn asks(mode: PermissionMode, command: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Schranz");
    std::fs::create_dir_all(project.join("build")).unwrap();
    let r = rig(mode, Some(&project), vec![calls(json!({"command": command, "cwd": project.display().to_string()})), says("ok")]).await;
    let mut events = r.events.resubscribe();
    let outcome = r.agent.send_with(&r.session, "go".into(), Via::Text, TurnOpts::default()).await.unwrap();
    let SendOutcome::Started { handle, .. } = outcome else { panic!("nothing runs, so the input starts a turn") };
    let wait = handle.wait();
    tokio::pin!(wait);
    loop {
        tokio::select! {
            _ = &mut wait => return r.spans.lock().unwrap().is_empty(),
            e = events.recv() => if let Ok(AgentEvent::ApprovalRequested(card)) = e {
                r.broker.resolve(&card.request_id, kagent_core::permission::ApprovalDecision::Deny { reason: Some("no".into()) }, kagent_core::permission::ApprovalVia::Click);
            }
        }
    }
}

/// Security review of 2026-12-27 (H2): what another shell or an unknown program is told to destroy asks, in `full` and in `trusted`.
#[tokio::test]
async fn a_command_for_another_shell_asks_in_full_and_in_trusted() {
    let mut silent = Vec::new();
    for mode in [PermissionMode::Full, PermissionMode::Trusted] {
        for command in [
            "ssh host <<'EOF'\nrm -rf /data\nEOF",
            "echo 'rm -rf /data' | ssh host bash",
            "sshpass -p x ssh host rm -rf /data",
            "konsole -e rm -rf ~/x",
            "awk 'BEGIN{system(\"rm -rf ~/x\")}'",
            "git -c alias.x='!rm -rf ~/x' x",
            "git push --force",
            "git push origin +main",
        ] {
            if !asks(mode, command).await {
                silent.push((mode, command));
            }
        }
    }
    assert!(silent.is_empty(), "ran without a card: {silent:#?}");
}

/// The cards the owner has too many of (2026-12-27): plain work in `full` runs.
#[tokio::test]
async fn plain_work_runs_in_full_without_a_card() {
    let mut carded = Vec::new();
    for command in ["jq . <<< \"$x\" 2>/dev/null", "rm -rf \"$PWD/build\"", "rm -rf ./build", "ssh host uptime", "konsole -e htop"] {
        if asks(PermissionMode::Full, command).await {
            carded.push(command);
        }
    }
    assert!(carded.is_empty(), "a card for: {carded:#?}");
}

/// What `full` does today with the work whose card is the owner's decision (full-control.md section 1): a change here is his to make.
#[tokio::test]
async fn the_cards_that_are_the_owners_to_decide() {
    let mut other = Vec::new();
    for (command, card) in [
        ("echo x > /srv/kagent-no-such-file", true),
        ("echo x > /tmp/kagent-no-such-file", false),
        ("echo x > ~/kagent-no-such-file", false),
        ("echo x > ../kagent-no-such-file", false),
        ("rm /tmp/kagent-no-such-file", true),
        ("kill 999999999", true),
        ("pkill kagent-no-such-program", true),
        ("rsync -a --delete a/ /srv/b/", false),
        ("chmod -R 700 /srv/x", false),
        ("chown -R me /srv/x", false),
        ("mv a /srv/b", false),
        ("cp a /srv/b", false),
        ("docker system prune -af", false),
        ("git restore .", false),
        ("git push origin --delete old", false),
    ] {
        if asks(PermissionMode::Full, command).await != card {
            other.push(command);
        }
    }
    assert!(other.is_empty(), "not as the spec says: {other:#?}");
}
