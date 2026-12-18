//! context.md section 5 in the loop, with the scripted model: a turn at its request limit. The script has the SHAPE of the session of
//! #297 (invented, nothing copied): the model searches with a new argument at every request, never answers, ignores the limit's note
//! and answers it with nothing and then with a line of narration. The owner still gets the daemon's account of the turn.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::agent::AgentConfig;
use kagent_core::model::ModelResponse;
use kagent_core::protocol::{AgentEvent, Message, Role, ToolCall, TurnStatus, Via};
use serde_json::json;

const LIMIT_ERROR: &str = "stopped after 8 model requests (max iterations)";

/// One call of `name` with an argument no other call of the script has (no identical call, so context.md section 4.9 never fires).
fn search(i: usize, name: &str) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: format!("c{i}"), name: name.into(), input: json!({"q": i}) }], ..Default::default() }
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

fn notes_of(request: &[Message]) -> Vec<&str> {
    request.iter().filter(|m| m.via == Via::Note).map(|m| m.content.as_str()).collect()
}

/// How the turn ended, and the text it streamed to the screen.
async fn finished(r: &mut Rig) -> (TurnStatus, Option<String>, String) {
    let mut streamed = String::new();
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(30), r.events.recv()).await.expect("the turn ends").unwrap() {
            AgentEvent::TextDelta { text, .. } => streamed.push_str(&text),
            AgentEvent::TurnFinished { status, error, .. } => return (status, error, streamed),
            _ => {}
        }
    }
}

async fn run(script: Vec<ModelResponse>) -> (Rig, TurnStatus, Option<String>, String) {
    let mut cfg: AgentConfig = config();
    cfg.max_iterations = 8;
    let mut r = rig_with(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), cfg).await;
    r.agent.set_todo(&r.session, vec![serde_json::from_value(json!({"content": "check the fix"})).unwrap(), serde_json::from_value(json!({"content": "run the tests"})).unwrap()]).await.unwrap();
    let _ = r.agent.send(&r.session, "sup".into(), Default::default()).await.unwrap();
    let (status, error, streamed) = finished(&mut r).await;
    (r, status, error, streamed)
}

#[tokio::test]
async fn a_turn_that_searches_to_the_limit_is_told_what_is_left_and_ends_with_the_daemons_account() {
    // 8 requests of calls (one of a tool that does not exist, so it fails), then the last request: a call only (dropped), then words
    // that only announce more work.
    let mut script: Vec<ModelResponse> = (0..8).map(|i| search(i, if i == 2 { "probe_nope" } else { "probe_a" })).collect();
    script.push(search(99, "probe_a"));
    script.push(say("Let me continue. First, let me check one more file:"));
    let (r, status, error, streamed) = run(script).await;

    assert_eq!((status, error.as_deref()), (TurnStatus::Failed, Some(LIMIT_ERROR)), "the error keeps its words");
    let requests = r.model.requests.lock().unwrap().clone();
    let declared = r.model.declared.lock().unwrap().clone();
    assert_eq!(requests.len(), 10, "8 requests, the last one, and its one retry");

    // The requests-left note: once, before the 7th request (6 of 8 used).
    let left: Vec<usize> = requests.iter().enumerate().filter(|(_, q)| notes_of(q).iter().any(|n| n.contains("model requests of this turn:"))).map(|(i, _)| i).collect();
    assert_eq!(left.first(), Some(&6), "first told at the 7th request: {left:?}");
    let note = notes_of(&requests[6]).into_iter().find(|n| n.contains("more with tools")).unwrap();
    assert!(note.contains("You have used 6 of the 8 model requests of this turn: 2 more with tools, counting this one, then one last answer without tools."), "{note}");
    assert!(!declared[6].is_empty() && !declared[7].is_empty() && declared[8].is_empty(), "requests 7 and 8 have tools, the 9th does not");
    let stored = r.store.load_messages(&r.session).await.unwrap();
    assert_eq!(stored.iter().filter(|m| m.via == Via::Note && m.content.contains("more with tools")).count(), 1, "stored once");

    // The last request has no tools; its empty answer is asked again once, with why.
    assert!(declared[8].is_empty() && declared[9].is_empty(), "no tools at the limit: {:?}", &declared[8..]);
    assert!(notes_of(&requests[8]).iter().any(|n| n.contains("You reached the limit of 8 model requests")));
    let again = notes_of(&requests[9]);
    assert!(again.iter().any(|n| n.contains("That answer had no text (tool calls are off for this request; the call in it was not run). Write the answer in words now.")), "{again:?}");

    // The model's words are kept and the daemon's account follows them in the same message (a subagent's report is the last answer):
    // counts, failures, open items, no tool output. The screen gets the account as streamed text too.
    let last = stored.last().unwrap();
    assert_eq!(last.role, Role::Assistant);
    let (words, account) = last.content.split_once("\n\n").unwrap();
    assert_eq!(words, "Let me continue. First, let me check one more file:", "the model's answer is kept before the account");
    assert!(account.starts_with("Stopped at the limit of 8 model requests of this turn, before the work was finished (this account is KAgent's, not the model's)."), "{account}");
    assert!(account.contains("- Ran: probe_a 7 times, probe_nope once (1 failed)."), "{account}");
    assert!(account.contains("- Still open: check the fix; run the tests."), "{account}");
    assert!(!account.contains("no answer at the limit"), "the model answered: {account}");
    assert!(account.contains("What was done is kept: a new message goes on from here"), "{account}");
    assert!(!account.contains("probe_a done"), "a tool's output never becomes the assistant's words: {account}");
    // The scripted model streams no words of its own (its deltas are the system text, empty here): the account is what was streamed.
    assert!(streamed.ends_with(account), "the screen gets the account: {streamed}");
}

#[tokio::test]
async fn empty_answers_at_the_limit_and_before_it_still_end_with_the_account() {
    // An empty answer at the 2nd request uses the turn's ordinary retry; two empty answers at the limit use the limit's own.
    let mut script: Vec<ModelResponse> = vec![search(0, "probe_a"), say(""), search(1, "probe_a")];
    script.extend((2..8).map(|i| search(i, "probe_b")));
    script.push(say(""));
    script.push(say(""));
    let (r, status, error, streamed) = run(script).await;

    assert_eq!((status, error.as_deref()), (TurnStatus::Failed, Some(LIMIT_ERROR)), "the limit's error, never \"the model gave no answer\"");
    assert_eq!(r.model.requests.lock().unwrap().len(), 11, "8 requests, one ordinary retry, the last one and its retry");
    let again = notes_of(r.model.requests.lock().unwrap().last().unwrap()).join("\n");
    assert!(again.contains("That answer had no text. Write the answer in words now."), "no call was dropped, so no word of one: {again}");
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let account = &stored.last().unwrap().content;
    assert!(account.contains("- Ran: probe_a 2 times, probe_b 6 times."), "{account}");
    assert!(account.contains("- The model gave no answer at the limit."), "{account}");
    assert_eq!(stored.last().unwrap().role, Role::Assistant);
    assert!(streamed.ends_with(account.as_str()), "{streamed}");
}

#[tokio::test]
async fn a_cancel_during_the_last_request_stores_no_account() {
    use kagent_core::agent::{Agent, AgentDeps};
    use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
    use kagent_core::session::SessionStore;
    use kagent_core::tool::ToolRegistry;
    let mut script: Vec<Result<ModelResponse, String>> = (0..8).map(|i| Ok(search(i, "probe_a"))).collect();
    script.push(Ok(say("Here is where it stands.")));
    let model = Held::new(script);
    *model.hold.lock().unwrap() = Some(8);
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, mut events) = tokio::sync::broadcast::channel(256);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ProbeTool::ro("probe_a", &Arc::new(Mutex::new(Spans::default())))));
    let cfg = AgentConfig { max_iterations: 8, ..config() };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), std::time::Duration::from_secs(120)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let _ = agent.send(&session, "go".into(), Via::Text).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(30), model.reached.notified()).await.expect("the last request");
    assert!(agent.cancel(&session).await);
    model.gate.notify_one();
    let AgentEvent::TurnFinished { status, .. } = wait_event(&mut events, 30, |e| matches!(e, AgentEvent::TurnFinished { .. })).await else { unreachable!() };
    assert_eq!(status, TurnStatus::Cancelled);
    let stored = store.load_messages(&session).await.unwrap();
    assert!(stored.iter().all(|m| !m.content.contains("Stopped at the limit")), "no account after a cancel");
}

#[tokio::test]
async fn continue_after_the_limit_starts_a_turn_with_a_fresh_budget_and_a_note() {
    // The turn stopped at the limit with the account as the last message; "Continue" (retry) goes on from there.
    let mut script: Vec<ModelResponse> = (0..8).map(|i| search(i, "probe_a")).collect();
    script.push(say("Searched; the cause is not found yet."));
    script.push(search(50, "probe_b"));
    script.push(say("Found it."));
    let (mut r, status, _, _) = run(script).await;
    assert_eq!(status, TurnStatus::Failed);
    let before = r.model.requests.lock().unwrap().len();
    let started = r.agent.retry(&r.session).await;
    assert!(matches!(started, Ok(kagent_core::agent::SendOutcome::Started { .. })), "{:?}", started.err().map(|e| e.to_string()));
    let (status, _, _) = finished(&mut r).await;
    assert_eq!(status, TurnStatus::Completed);
    let requests = r.model.requests.lock().unwrap().clone();
    let declared = r.model.declared.lock().unwrap().clone();
    assert_eq!(requests.len() - before, 2);
    assert!(!declared[before].is_empty(), "tools again: a new budget");
    assert!(notes_of(&requests[before]).iter().any(|n| n.contains("The owner asked to go on after the request limit of the last turn")), "{:?}", notes_of(&requests[before]));
    let stored = r.store.load_messages(&r.session).await.unwrap();
    assert_eq!(stored.iter().filter(|m| m.role == Role::User && m.via != Via::Note).count(), 1, "no owner message is added");
    assert_eq!(stored.last().unwrap().content, "Found it.");
}

#[tokio::test]
async fn a_voice_or_telegram_turn_streams_the_account_to_the_page_and_keeps_it_out_of_its_result() {
    // The page shows the account live (review of 2026-12-18, finding 5); pipeline voice skips that one delta (`is_limit_account`), and
    // the turn's text, which live voice and Telegram say, holds the model's words only: they add one short line in place of the account.
    for via in [Via::Voice, Via::Telegram] {
        let mut script: Vec<ModelResponse> = (0..8).map(|i| search(i, "probe_a")).collect();
        script.push(say("Searched."));
        let mut cfg: AgentConfig = config();
        cfg.max_iterations = 8;
        let mut r = rig_with(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), cfg).await;
        let _ = r.agent.send(&r.session, "find it".into(), via).await.unwrap();
        let mut deltas = Vec::new();
        let status = loop {
            match tokio::time::timeout(std::time::Duration::from_secs(30), r.events.recv()).await.expect("the turn ends").unwrap() {
                AgentEvent::TextDelta { text, .. } => deltas.push(text),
                AgentEvent::TurnFinished { status, .. } => break status,
                _ => {}
            }
        };
        assert_eq!(status, TurnStatus::Failed, "{via:?}");
        let account: Vec<&String> = deltas.iter().filter(|d| d.contains("Stopped at the limit of 8 model requests")).collect();
        assert_eq!(account.len(), 1, "{via:?}: the account streams once, live on the page: {deltas:?}");
        assert!(kagent_core::agent::is_limit_account(account[0]), "{via:?}: the speech path knows it: {:?}", account[0]);
        assert!(deltas.iter().filter(|d| !d.contains("Stopped at the limit")).all(|d| !kagent_core::agent::is_limit_account(d)), "{via:?}: only that delta");
        let result = r.agent.wait_idle(&r.session).await;
        assert!(!result.text.contains("Stopped at the limit"), "{via:?}: the result holds the model's words only: {:?}", result.text);
        let stored = r.store.load_messages(&r.session).await.unwrap();
        assert!(stored.last().unwrap().content.contains("Stopped at the limit of 8 model requests"), "{via:?}: the account is in the conversation");
    }
    assert_eq!(kagent_core::agent::short_ending("stopped after 8 model requests (max iterations)").as_deref(), Some("Stopped at the request limit of 8 model requests; what was done and what is open is in the conversation."));
    assert_eq!(kagent_core::agent::short_ending("provider error 401"), None);
    assert!(!kagent_core::agent::is_limit_account("Stopped at the limit of my patience."), "a model's own words are not the account");
}
