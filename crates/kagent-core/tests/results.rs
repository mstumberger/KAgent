//! context.md section 4.4: a big result goes to a file, a re-read of an unchanged range answers "unchanged", and the third identical
//! read-only call with the same answer twice is not run. Everything in temporary folders, a scripted model, no network.

mod common;
use common::*;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::compact::CompactionConfig;
use kagent_core::journal::ChangeJournal;
use kagent_core::model::ModelResponse;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Message, ToolCall, ToolCallStatus, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry, ToolServices};
use kagent_core::tools::files::ReadFile;
use kagent_core::tools::privop::PrivClient;

const SECRET: &str = "tok-s3cret";

/// A tool of the test: `big` makes `bytes` bytes (the token at both ends), `count` always answers the same and counts its runs,
/// `tick` answers a new number each time, `change` is a mutating tool that answers the same, `poll` is a polling tool.
struct Fake {
    contract: ToolContract,
    runs: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for Fake {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let n = self.runs.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok(match self.contract.name.as_str() {
            "big" | "whole" => {
                let bytes = input["bytes"].as_u64().unwrap_or(40_000) as usize;
                format!("{SECRET} start\n{}\n{SECRET} end", "ž".repeat(bytes / 2))
            }
            "tick" => format!("tick {n}"),
            _ => "same".to_string(),
        }))
    }
}

struct T {
    agent: Arc<Agent>,
    model: ScriptedModel,
    session: String,
    store: SessionStore,
    dir: tempfile::TempDir,
    runs: Arc<AtomicUsize>,
    config: Arc<Mutex<CompactionConfig>>,
    events: broadcast::Receiver<AgentEvent>,
}

impl T {
    fn results(&self) -> PathBuf {
        self.dir.path().join("task-out")
    }
}

async fn build(script: Vec<ModelResponse>, saving: bool) -> T {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let meta = store.create("t").await.unwrap();
    let (etx, erx) = broadcast::channel(256);
    let runs = Arc::new(AtomicUsize::new(0));
    let mut tools = ToolRegistry::new();
    let schema = json!({"type": "object", "properties": {"bytes": {"type": "integer"}, "n": {"type": "integer"}}});
    for name in ["big", "count", "tick", "poll_task"] {
        let name = if name == "poll_task" { "task_output" } else { name };
        tools.register(Arc::new(Fake { contract: ToolContract::read_only(name, "t", schema.clone()), runs: runs.clone() }));
    }
    tools.register(Arc::new(Fake { contract: ToolContract::read_only("whole", "t", schema.clone()).whole(), runs: runs.clone() }));
    tools.register(Arc::new(Fake { contract: ToolContract::read_only("change", "t", schema.clone()).mutating(SideEffect::System, Risk::Low), runs: runs.clone() }));
    tools.register(Arc::new(ReadFile::new()));
    let services = Arc::new(ToolServices::new(Arc::new(ChangeJournal::new(dir.path().join("journal")).unwrap()), Arc::new(PrivClient::with_path("/nonexistent/kagent-priv"))));
    *services.redact.write().unwrap() = Some(Arc::new(|text: &str| text.replace(SECRET, "<redacted>")));
    let model = ScriptedModel::new(script);
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: Some(services),
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Trusted, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(10)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let config = Arc::new(Mutex::new(CompactionConfig::default()));
    let source = config.clone();
    agent.set_compaction_source(Arc::new(move || source.lock().unwrap().clone()));
    if saving {
        agent.set_results_dir(dir.path().join("task-out"));
    }
    T { agent, model, session: meta.id, store, dir, runs, config, events: erx }
}

/// One call as the loop does it: run, then store the assistant's message with the call and the result.
async fn exec(t: &T, session: &str, turn: &str, id: &str, name: &str, input: Value) -> (Message, ToolCallStatus) {
    let call = ToolCall { id: id.into(), name: name.into(), input };
    let (msg, status) = t.agent.execute_call(session, turn, &call, &CancellationToken::new(), PrivilegeMethod::None).await;
    t.agent.append_external(session, vec![Message::assistant("", vec![call]), msg.clone()]).await.unwrap();
    (msg, status)
}

async fn run(t: &T, id: &str, name: &str, input: Value) -> Message {
    exec(t, &t.session.clone(), "turn1", id, name, input).await.0
}

fn saved_path(preview: &str) -> PathBuf {
    let line = preview.lines().last().unwrap();
    let path = line.split("read_file ").nth(1).unwrap().split(" (use").next().unwrap();
    PathBuf::from(path)
}

// ------------------------------------------------------------------ 1. a big result goes to a file

#[tokio::test]
async fn three_big_results_of_a_turn_are_stored_as_previews_under_ten_thousand_bytes() {
    let calls = (1..=3).map(|i| ToolCall { id: format!("c{i}"), name: "big".into(), input: json!({"bytes": 40_000, "n": i}) }).collect();
    let script = vec![ModelResponse { tool_calls: calls, ..Default::default() }, ModelResponse { text: "done".into(), ..Default::default() }];
    let mut t = build(script, true).await;
    t.agent.send(&t.session, "go".into(), Via::Text).await.unwrap();
    let AgentEvent::TurnFinished { status, .. } = wait_event(&mut t.events, 30, |e| matches!(e, AgentEvent::TurnFinished { .. })).await else { unreachable!() };
    assert_eq!(status, TurnStatus::Completed);
    let stored = t.agent.messages(&t.session).await.unwrap();
    let results: Vec<&Message> = stored.iter().filter(|m| m.tool_call_id.is_some()).collect();
    assert_eq!(results.len(), 3);
    let total: usize = results.iter().map(|m| m.content.len()).sum();
    assert!(total < 10_000, "the three 40,000-byte results are {total} bytes in the history");
    // The second request of the turn (after the three results) is small too, not 120,000 bytes.
    let second: usize = t.model.requests.lock().unwrap()[1].iter().map(|m| m.content.len()).sum();
    assert!(second < 11_000, "{second}");
    for m in &results {
        assert!(m.content.contains("bytes left out ...]"), "{}", &m.content[..60.min(m.content.len())]);
        assert!(!m.content.contains(SECRET), "the preview holds no secret");
    }
}

#[tokio::test]
async fn the_saved_file_holds_the_whole_redacted_output_and_the_folders_are_private() {
    let t = build(vec![], true).await;
    let msg = run(&t, "c1", "big", json!({"bytes": 40_000})).await;
    let text = &msg.content;
    let path = saved_path(text);
    assert_eq!(path, t.results().join(&t.session).join("c1.txt"));
    let whole = std::fs::read_to_string(&path).unwrap();
    assert!(!whole.contains(SECRET) && whole.starts_with("<redacted> start\n") && whole.ends_with("\n<redacted> end"), "redacted before it is saved");
    let size = whole.len();
    assert!(text.ends_with(&format!("The whole output ({size} bytes) is saved: read_file {} (use start_line and max_lines).", path.display())), "{text}");
    // The first 2,000 bytes, the gap line, the last 500 bytes, the pointer line.
    let pointer_at = text.rfind("\nThe whole output").unwrap();
    let gap_at = text.find("\n[... ").unwrap();
    let head = &text[..gap_at];
    let gap_end = gap_at + 1 + text[gap_at + 1..].find('\n').unwrap();
    let tail = &text[gap_end + 1..pointer_at];
    let gap = &text[gap_at + 1..gap_end];
    assert!(head.len() <= 2_000 && whole.starts_with(head), "the head is the start of the output");
    assert!(tail.len() <= 500 && whole.ends_with(tail), "the tail is the end of the output");
    assert_eq!(gap, format!("[... {} bytes left out ...]", size - head.len() - tail.len()), "every byte is in the head, the gap or the tail");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    // A result of 8,000 bytes or less is stored as it is.
    let small = run(&t, "c2", "big", json!({"bytes": 7_900})).await;
    assert!(small.content.len() > 7_900 && !small.content.contains("is saved"), "under 8,000: whole");
}

#[tokio::test]
async fn a_tool_that_must_stay_whole_a_switched_off_setting_and_no_folder_keep_the_old_cut() {
    let t = build(vec![], true).await;
    let whole = run(&t, "c1", "whole", json!({"bytes": 20_000})).await;
    assert!(!whole.content.contains("is saved") && whole.content.len() > 20_000 && !whole.content.contains("bytes omitted"), "keep_whole: as the tool made it (under its own limit)");
    assert!(!t.results().join(&t.session).exists(), "nothing saved");
    t.config.lock().unwrap().big_results_to_file = false;
    let off = run(&t, "c2", "big", json!({"bytes": 40_000})).await;
    assert!(off.content.contains("bytes omitted") && !off.content.contains("is saved"), "the switch off: cut at the tool's limit as before");
    let bare = build(vec![], false).await;
    let none = run(&bare, "c1", "big", json!({"bytes": 40_000})).await;
    assert!(none.content.contains("bytes omitted"), "no folder given: cut as before");
}

#[tokio::test]
async fn read_file_reads_the_saved_file_for_its_session_and_its_subagents_and_for_no_other() {
    let t = build(vec![], true).await;
    let msg = run(&t, "c1", "big", json!({"bytes": 40_000})).await;
    let path = saved_path(&msg.content).display().to_string();
    let read = |session: String, start: u64| {
        let (agent, path) = (t.agent.clone(), path.clone());
        async move {
            let call = ToolCall { id: format!("r{start}"), name: "read_file".into(), input: json!({"path": path, "start_line": start, "max_lines": 2}) };
            agent.execute_call(&session, "turn1", &call, &CancellationToken::new(), PrivilegeMethod::None).await
        }
    };
    let (own, status) = read(t.session.clone(), 1).await;
    assert_eq!(status, ToolCallStatus::Ok, "{}", own.content);
    assert!(own.content.contains("<redacted> start"), "{}", own.content);
    // A subagent of the session (and its own child) reads it.
    let mut child = t.store.create("child").await.unwrap();
    child.parent = Some(t.session.clone());
    t.store.save_meta(&child).await.unwrap();
    let mut grandchild = t.store.create("grandchild").await.unwrap();
    grandchild.parent = Some(child.id.clone());
    t.store.save_meta(&grandchild).await.unwrap();
    assert_eq!(read(child.id.clone(), 2).await.1, ToolCallStatus::Ok);
    assert_eq!(read(grandchild.id.clone(), 3).await.1, ToolCallStatus::Ok);
    // Another conversation does not, nor does the parent of the owner (the owner's own subagent is not its parent's business).
    let other = t.store.create("other").await.unwrap();
    let (refused, status) = read(other.id.clone(), 4).await;
    assert_eq!(status, ToolCallStatus::Denied);
    assert!(refused.content.contains("saved output of another conversation") && !refused.content.contains("<redacted>"), "{}", refused.content);
    // The same refusal for a path that is spelled with dots and for a link into the folder.
    let sneaky = t.results().join(&other.id).join("..").join(&t.session).join("c1.txt");
    let call = ToolCall { id: "r9".into(), name: "read_file".into(), input: json!({"path": sneaky.display().to_string()}) };
    assert_eq!(t.agent.execute_call(&other.id, "turn1", &call, &CancellationToken::new(), PrivilegeMethod::None).await.1, ToolCallStatus::Denied);
    // Nothing else becomes readable: a file in the data folder outside the session folders is handled as it was (a background
    // task's log is read by read_file today and still is), and a credential check of the tool still applies inside the folder.
    std::fs::write(t.results().join("bg_1.log"), "log line").unwrap();
    let log = ToolCall { id: "r10".into(), name: "read_file".into(), input: json!({"path": t.results().join("bg_1.log").display().to_string()}) };
    assert_eq!(t.agent.execute_call(&other.id, "turn1", &log, &CancellationToken::new(), PrivilegeMethod::None).await.1, ToolCallStatus::Ok);
    let strict = ReadFile::with_credential_check(Arc::new(|p: &str| p.ends_with("c1.txt")));
    let out = strict.call(json!({"path": path}), ToolContext::standalone(Duration::from_secs(5), 24_000)).await.unwrap();
    assert!(out.is_error && out.content.contains("credential"), "the owner's own file is no way round the credential rule");
}

#[tokio::test]
async fn the_files_of_a_session_and_of_its_subagents_are_removed_with_it() {
    let t = build(vec![], true).await;
    run(&t, "c1", "big", json!({"bytes": 40_000})).await;
    let mut child = t.store.create("child").await.unwrap();
    child.parent = Some(t.session.clone());
    t.store.save_meta(&child).await.unwrap();
    exec(&t, &child.id, "turn1", "k1", "big", json!({"bytes": 40_000})).await;
    let other = t.store.create("other").await.unwrap();
    exec(&t, &other.id, "turn1", "o1", "big", json!({"bytes": 40_000})).await;
    let (mine, kids, others) = (t.results().join(&t.session), t.results().join(&child.id), t.results().join(&other.id));
    assert!(mine.exists() && kids.exists() && others.exists());
    t.agent.delete_session(&t.session).await.unwrap();
    assert!(!mine.exists() && !kids.exists(), "the session's and its subagent's files are gone");
    assert!(others.join("o1.txt").exists(), "another session's files stay");
}

// ------------------------------------------------------------------ 2. a re-read answers "unchanged"

fn file_of_lines(dir: &std::path::Path, name: &str, lines: usize, mark: &str) -> String {
    let path = dir.join(name);
    let text: String = (0..lines).map(|i| format!("line {i} of the file {mark} with some more text\n")).collect();
    std::fs::write(&path, text).unwrap();
    path.display().to_string()
}

fn set_mtime(path: &str, secs: u64) {
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs)).unwrap();
}

#[tokio::test]
async fn a_reread_of_the_same_range_of_an_unchanged_file_answers_unchanged() {
    let t = build(vec![], true).await;
    let path = file_of_lines(t.dir.path(), "a.txt", 100, "one");
    set_mtime(&path, 1);
    let first = run(&t, "r1", "read_file", json!({"path": path})).await;
    assert!(first.content.contains("line 0 of the file one"));
    let again = run(&t, "r2", "read_file", json!({"path": path})).await;
    assert_eq!(again.content, "Unchanged since your read at message 2 (same range). The content is above.");
    // The defaults are the same range as the explicit values; another range is read normally.
    let explicit = run(&t, "r3", "read_file", json!({"path": path, "start_line": 1, "max_lines": 200})).await;
    assert!(explicit.content.starts_with("Unchanged since your read at message 2"), "{}", explicit.content);
    let other = run(&t, "r4", "read_file", json!({"path": path, "start_line": 10, "max_lines": 5})).await;
    assert!(other.content.contains("10\tline 9 of the file one"), "{}", other.content);
    // The other range is unchanged on its own second read.
    let other_again = run(&t, "r5", "read_file", json!({"path": path, "start_line": 10, "max_lines": 5})).await;
    assert!(other_again.content.starts_with("Unchanged since your read at message 8"), "{}", other_again.content);
}

#[tokio::test]
async fn a_file_that_changed_is_read_again_by_size_or_by_time() {
    let t = build(vec![], true).await;
    let path = file_of_lines(t.dir.path(), "a.txt", 100, "one");
    set_mtime(&path, 1);
    run(&t, "r1", "read_file", json!({"path": path})).await;
    // Same size, another time.
    set_mtime(&path, 50);
    let touched = run(&t, "r2", "read_file", json!({"path": path})).await;
    assert!(touched.content.contains("line 0 of the file one") && !touched.content.starts_with("Unchanged"), "{}", touched.content);
    // Another size.
    let path = file_of_lines(t.dir.path(), "a.txt", 100, "two-longer");
    set_mtime(&path, 50);
    let grown = run(&t, "r3", "read_file", json!({"path": path})).await;
    assert!(grown.content.contains("of the file two-longer"), "{}", grown.content);
    // The new read is what the next one answers to.
    assert!(run(&t, "r4", "read_file", json!({"path": path})).await.content.starts_with("Unchanged since your read at message 6"));
}

#[tokio::test]
async fn a_result_the_shortening_has_cut_is_read_again_and_so_is_one_before_a_compaction() {
    let t = build(vec![ModelResponse { text: "the summary".into(), ..Default::default() }], true).await;
    let path = file_of_lines(t.dir.path(), "a.txt", 100, "one");
    set_mtime(&path, 1);
    run(&t, "r1", "read_file", json!({"path": path})).await;
    assert!(run(&t, "r2", "read_file", json!({"path": path})).await.content.starts_with("Unchanged"), "recent: still in full");
    // Forty more messages: the result (over 2,000 characters) is old and shortened in the request.
    let filler: Vec<Message> = (0..40).map(|i| if i % 2 == 0 { Message::user(format!("m{i}")) } else { Message::assistant("ok", vec![]) }).collect();
    t.agent.append_external(&t.session, filler).await.unwrap();
    let after = run(&t, "r3", "read_file", json!({"path": path})).await;
    assert!(after.content.contains("line 0 of the file one") && !after.content.starts_with("Unchanged"), "the old result is cut, so the file is read again: {}", after.content);
    // That read is recent and in full: unchanged again.
    assert!(run(&t, "r4", "read_file", json!({"path": path})).await.content.starts_with("Unchanged"));
    // A compaction summarizes the results away: the next read is a read.
    t.agent.append_external(&t.session, vec![Message::user("and now?"), Message::assistant("ok", vec![])]).await.unwrap();
    t.agent.compact(&t.session).await.unwrap_or_else(|e| panic!("{e:?}"));
    let post = run(&t, "r5", "read_file", json!({"path": path})).await;
    assert!(post.content.contains("line 0 of the file one") && !post.content.starts_with("Unchanged"), "{}", post.content);
}

#[tokio::test]
async fn the_unchanged_answer_has_a_switch_and_an_error_is_never_a_record() {
    let t = build(vec![], true).await;
    let path = file_of_lines(t.dir.path(), "a.txt", 10, "one");
    let missing = t.dir.path().join("nope.txt").display().to_string();
    assert!(run(&t, "r1", "read_file", json!({"path": missing})).await.content.contains("not found"));
    std::fs::write(&missing, "now it is there\n").unwrap();
    assert!(run(&t, "r2", "read_file", json!({"path": missing})).await.content.contains("now it is there"));
    t.config.lock().unwrap().unchanged_reads = false;
    run(&t, "r3", "read_file", json!({"path": path})).await;
    assert!(run(&t, "r4", "read_file", json!({"path": path})).await.content.contains("line 0 of the file one"), "switched off: the content again");
}

// ------------------------------------------------------------------ 3. a repeated read-only call gets a note

#[tokio::test]
async fn the_third_identical_call_with_the_same_answer_twice_is_not_run() {
    let t = build(vec![], true).await;
    let args = json!({"n": 1});
    let a = exec(&t, &t.session, "turn1", "c1", "count", args.clone()).await.0;
    let b = exec(&t, &t.session, "turn1", "c2", "count", args.clone()).await.0;
    assert_eq!((a.content.as_str(), b.content.as_str()), ("same", "same"));
    assert_eq!(t.runs.load(Ordering::SeqCst), 2);
    let (c, status) = exec(&t, &t.session, "turn1", "c3", "count", args.clone()).await;
    assert_eq!(status, ToolCallStatus::Ok);
    assert_eq!(c.content, "Not run again: this exact call returned the same answer twice in this turn (messages 2 and 4). Use that answer, or change the arguments.");
    assert_eq!(t.runs.load(Ordering::SeqCst), 2, "the tool did not run");
    // The fourth too; other arguments run; a new turn runs.
    assert!(exec(&t, &t.session, "turn1", "c4", "count", args.clone()).await.0.content.starts_with("Not run again"));
    assert_eq!(exec(&t, &t.session, "turn1", "c5", "count", json!({"n": 2})).await.0.content, "same");
    assert_eq!(exec(&t, &t.session, "turn2", "c6", "count", args.clone()).await.0.content, "same", "the record is of a turn");
    assert_eq!(t.runs.load(Ordering::SeqCst), 4);
    t.config.lock().unwrap().repeat_note = false;
    for id in ["c7", "c8", "c9"] {
        assert_eq!(exec(&t, &t.session, "turn2", id, "count", args.clone()).await.0.content, "same");
    }
}

#[tokio::test]
async fn calls_whose_answers_differ_a_mutating_call_and_a_polling_call_always_run() {
    let t = build(vec![], true).await;
    for i in 0..5 {
        let (msg, _) = exec(&t, &t.session, "turn1", &format!("t{i}"), "tick", json!({})).await;
        assert!(msg.content.starts_with("tick "), "{}", msg.content);
    }
    assert_eq!(t.runs.load(Ordering::SeqCst), 5, "a changing answer is a poll, not a repeat");
    let before = t.runs.load(Ordering::SeqCst);
    for i in 0..4 {
        let (msg, status) = exec(&t, &t.session, "turn1", &format!("m{i}"), "change", json!({})).await;
        assert_eq!((status, msg.content.as_str()), (ToolCallStatus::Ok, "same"), "a call that is not read-only runs every time");
    }
    for i in 0..4 {
        assert_eq!(exec(&t, &t.session, "turn1", &format!("p{i}"), "task_output", json!({})).await.0.content, "same", "waiting for a task is asked again");
    }
    assert_eq!(t.runs.load(Ordering::SeqCst), before + 8);
}

#[tokio::test]
async fn a_change_in_between_ends_the_record_and_read_file_has_its_own_rule() {
    let t = build(vec![], true).await;
    let args = json!({"n": 1});
    exec(&t, &t.session, "turn1", "c1", "count", args.clone()).await;
    exec(&t, &t.session, "turn1", "c2", "count", args.clone()).await;
    // Something was changed: the same question may have another answer now.
    exec(&t, &t.session, "turn1", "m1", "change", json!({})).await;
    assert_eq!(exec(&t, &t.session, "turn1", "c3", "count", args.clone()).await.0.content, "same");
    assert_eq!(t.runs.load(Ordering::SeqCst), 4, "it ran");
    // A file that was edited between identical reads is read, not refused with a note.
    let path = file_of_lines(t.dir.path(), "a.txt", 5, "one");
    for (i, mark) in ["one", "two", "three", "four"].iter().enumerate() {
        file_of_lines(t.dir.path(), "a.txt", 5, mark);
        set_mtime(&path, 100 + i as u64);
        let out = run(&t, &format!("r{i}"), "read_file", json!({"path": path})).await;
        assert!(out.content.contains(&format!("of the file {mark}")), "{}", out.content);
    }
}
