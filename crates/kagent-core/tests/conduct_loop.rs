//! agent-loop.md section I (#309) in the loop, with the scripted model (no network, no real model): words after silent rounds, the
//! owner's newest message after the task note, no fourth identical call. The conversations are invented; they follow the shape of the
//! owner's session of 2026-12-19 (a window program run as `timeout N <program>` again and again, two new messages of the owner).

mod common;
use common::*;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::conduct::{quiet_note, SAME_CALL_REFUSAL};
use kagent_core::agent::task_file::{NOTE_NEWEST, NOTE_STALE};
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Message, ToolCall, TurnStatus, Via};
use kagent_core::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use serde_json::{json, Value};

/// A read-only tool that counts its runs and answers a fixed text.
struct Counted(ToolContract, Arc<AtomicUsize>);

#[async_trait]
impl Tool for Counted {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("exit code: 124"))
    }
}

struct Tools {
    shell: Arc<AtomicUsize>,
    poll: Arc<AtomicUsize>,
}

fn one(id: &str, name: &str, input: Value) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: id.into(), name: name.into(), input }], ..Default::default() }
}

fn reads(first: usize, n: usize) -> ModelResponse {
    ModelResponse { tool_calls: (first..first + n).map(|i| ToolCall { id: format!("r{i}"), name: "read_it".into(), input: json!({"path": format!("/b/f{i}")}) }).collect(), ..Default::default() }
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

/// A rig whose tools are `read_it`, a fake `shell`, `write_file` and `task_output` (read-only fakes: no card, nothing runs).
async fn rig_conduct(script: Vec<ModelResponse>, max_iterations: usize) -> (Rig, Tools) {
    let dir = tempfile::tempdir().unwrap();
    let store = kagent_core::session::SessionStore::new(dir.path()).unwrap();
    let meta = store.create("t").await.unwrap();
    let model = ScriptedModel::new(script);
    let (etx, events) = tokio::sync::broadcast::channel(512);
    let t = Tools { shell: Arc::new(AtomicUsize::new(0)), poll: Arc::new(AtomicUsize::new(0)) };
    let mut tools = ToolRegistry::new();
    let schema = || json!({"type": "object"});
    tools.register(Arc::new(Counted(ToolContract::read_only("read_it", "reads a thing", schema()), Arc::new(AtomicUsize::new(0)))));
    tools.register(Arc::new(Counted(ToolContract::read_only("shell", "runs a command", schema()), t.shell.clone())));
    tools.register(Arc::new(Counted(ToolContract::read_only("write_file", "writes a file", schema()), Arc::new(AtomicUsize::new(0)))));
    tools.register(Arc::new(Counted(ToolContract::read_only("task_output", "reads a task", schema()), t.poll.clone())));
    let todo = kagent_core::todo::TodoAccess::default();
    tools.register(Arc::new(kagent_core::todo::TodoWrite::new(todo.clone())));
    let cfg = AgentConfig { max_iterations, ..config() };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(60)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    todo.attach(&agent);
    let broker = agent.broker().clone();
    (Rig { agent, model, store, broker, events, session: meta.id, _dir: dir }, t)
}

async fn run(r: &Rig, text: &str) -> TurnStatus {
    r.agent.send(&r.session, text.into(), Via::Text).await.unwrap();
    r.agent.wait_idle(&r.session).await.status
}

fn quiet_notes(request: &[Message]) -> usize {
    request.iter().filter(|m| m.via == Via::Note && m.content.contains("rounds of tool calls in a row without a word to the owner")).count()
}

/// I.1: after 8 silent rounds the 9th request carries the note, once; then the count starts again.
#[tokio::test]
async fn eight_silent_rounds_bring_the_note_and_the_count_starts_again() {
    let script: Vec<ModelResponse> = (0..10).map(|i| one(&format!("c{i}"), "read_it", json!({"path": format!("/b/{i}")}))).chain([say("done")]).collect();
    let (r, _) = rig_conduct(script, 20).await;
    assert_eq!(run(&r, "test the plugin").await, TurnStatus::Completed);
    let requests = r.model.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 11);
    for (i, req) in requests.iter().enumerate() {
        let want = usize::from(i >= 8);
        assert_eq!(quiet_notes(req), want, "request {}: the note is stored once, at the 9th request, and carried after", i + 1);
    }
    let note = requests[8].iter().find(|m| m.via == Via::Note && m.content.contains("without a word")).unwrap();
    assert!(note.content.ends_with(&format!("- {}", quiet_note(8))), "{}", note.content);
    assert!(!requests[7].iter().any(|m| m.content.contains("without a word")), "not before 8 rounds");
}

/// I.1: text with the calls resets the count; `silentRounds: 0` switches the note off.
#[tokio::test]
async fn words_reset_the_count_and_zero_is_off() {
    let mut script: Vec<ModelResponse> = Vec::new();
    for i in 0..10 {
        let mut step = one(&format!("c{i}"), "read_it", json!({"path": format!("/b/{i}")}));
        if i == 5 {
            step.text = "Reading the build folder to find the program.".into();
        }
        script.push(step);
    }
    script.push(say("done"));
    let (r, _) = rig_conduct(script.clone(), 20).await;
    run(&r, "test the plugin").await;
    assert!(r.model.requests.lock().unwrap().iter().all(|req| quiet_notes(req) == 0), "5 and 4 silent rounds: never 8 in a row");

    let silent: Vec<ModelResponse> = (0..10).map(|i| one(&format!("c{i}"), "read_it", json!({"path": format!("/b/{i}")}))).chain([say("done")]).collect();
    let (r, _) = rig_conduct(silent, 20).await;
    r.agent.set_silent_rounds_source(Arc::new(|| 0));
    run(&r, "test the plugin").await;
    assert!(r.model.requests.lock().unwrap().iter().all(|req| quiet_notes(req) == 0), "0 is off");
}

/// I.2: a new turn of the owner in a conversation with a task file: the note first, the owner's words last; a copy naming an older
/// message does not stop the next note.
#[tokio::test]
async fn the_owners_new_message_comes_after_the_task_note_and_outranks_the_goal() {
    let (r, _) = rig_conduct(vec![reads(0, 4), reads(4, 4), reads(8, 4), say("looking for a host"), say("ok"), say("ok")], 20).await;
    r.agent.set_todo(&r.session, vec![kagent_core::todo::TodoItemInput { content: "install a plugin host".into(), status: None, priority: None }]).await.unwrap();
    assert_eq!(run(&r, "test the vst").await, TurnStatus::Completed);

    assert_eq!(run(&r, "start the standalone").await, TurnStatus::Completed);
    let requests = r.model.requests.lock().unwrap().clone();
    let first = &requests[4];
    let note = first.iter().position(|m| m.via == Via::Note && m.content.contains("Where the work stands")).expect("the file is given");
    let owner = first.iter().position(|m| m.content == "start the standalone").unwrap();
    assert!(note < owner, "the old plan first, the owner's new words after it");
    assert_eq!(first.iter().rposition(|m| m.is_user_turn()), Some(owner), "his message is the newest of the owner");
    let text = &first[note].content;
    assert!(text.contains("Goal: test the vst\nLatest request: start the standalone\n"), "{text}");
    assert!(text.ends_with(NOTE_NEWEST), "{text}");
    let stored = r.agent.messages(&r.session).await.unwrap();
    let (n, o) = (stored.iter().position(|m| m.content.contains("Where the work stands")).unwrap(), stored.iter().position(|m| m.content == "start the standalone").unwrap());
    assert!(n < o, "stored in the same order");

    // The third message: the copy carried names the second one. Not a second copy (context.md section 4.5: once), but the short note
    // that the owner's newest message, right after it, outranks the task file.
    assert_eq!(run(&r, "stop installing and tell me what you found").await, TurnStatus::Completed);
    let requests = r.model.requests.lock().unwrap().clone();
    let third = &requests[5];
    assert_eq!(third.iter().filter(|m| m.via == Via::Note && m.content.contains("Where the work stands")).count(), 1, "one copy");
    let stale = third.iter().position(|m| m.via == Via::Note && m.content.ends_with(NOTE_STALE)).expect("the short note");
    let owner = third.iter().position(|m| m.content == "stop installing and tell me what you found").unwrap();
    assert_eq!(stale + 1, owner, "right before the owner's words");

    let file = std::fs::read_to_string(r.store.task_path(&r.session)).unwrap();
    assert!(file.contains("Latest request: stop installing and tell me what you found\n"), "the file names the newest message: {file}");
}

/// I.3: `timeout N X` with the same kind of result three times: the fourth is not run. A file edit in between lets it run.
#[tokio::test]
async fn a_fourth_identical_call_is_not_run_and_an_edit_makes_it_new_work() {
    let cmd = |n: u32| json!({"command": format!("timeout {n} /b/run/App < /dev/null 2>&1; echo \"exit: $?\"")});
    let script = vec![one("a", "shell", cmd(5)), one("b", "shell", cmd(3)), one("c", "shell", cmd(2)), one("d", "shell", cmd(1)), one("e", "write_file", json!({"path": "/b/x"})), one("f", "shell", cmd(1)), say("done")];
    let (r, t) = rig_conduct(script, 20).await;
    assert_eq!(run(&r, "start standalone").await, TurnStatus::Completed);
    assert_eq!(t.shell.load(Ordering::SeqCst), 4, "three runs, the refusal, then one more after the edit");
    let stored = r.agent.messages(&r.session).await.unwrap();
    let result = |id: &str| stored.iter().find(|m| m.tool_call_id.as_deref() == Some(id)).unwrap().content.clone();
    assert_eq!(result("d"), SAME_CALL_REFUSAL);
    assert_eq!(result("f"), "exit code: 124");
}

/// I.3: a polling tool is never refused, and a new turn starts the count again.
#[tokio::test]
async fn polling_is_never_refused_and_a_new_turn_counts_again() {
    let poll = || one("p", "task_output", json!({"id": "t1"}));
    let (r, t) = rig_conduct(vec![poll(), poll(), poll(), poll(), poll(), say("still running")], 20).await;
    run(&r, "wait for it").await;
    assert_eq!(t.poll.load(Ordering::SeqCst), 5);

    let cmd = |n: u32| json!({"command": format!("timeout {n} /b/run/App")});
    let script = vec![one("a", "shell", cmd(3)), one("b", "shell", cmd(2)), one("c", "shell", cmd(1)), say("stopped"), one("d", "shell", cmd(1)), say("ran")];
    let (r, t) = rig_conduct(script, 20).await;
    run(&r, "run it").await;
    run(&r, "run it once more").await;
    assert_eq!(t.shell.load(Ordering::SeqCst), 4, "the next turn's first call runs");
}
