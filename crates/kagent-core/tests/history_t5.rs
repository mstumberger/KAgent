//! plans/token-costs.md T5 in the loop, with the scripted model: no edit of earlier messages for a provider that binds replayed
//! reasoning to the history (context.md section 6.6), the paid compaction line (compaction.md section 1), and the files read again
//! after a summary (compaction.md section 9).

mod common;
use common::*;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use kagent_core::agent::restore::RESTORE_LEAD;
use kagent_core::agent::spend::rules::{Caps, Spent};
use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::agent::AgentConfig;
use kagent_core::compact::CompactionConfig;
use kagent_core::model::ModelResponse;
use kagent_core::protocol::{AgentEvent, Message, ToolCall, TurnStatus, Usage, Via};
use kagent_core::todo::TodoItemInput;
use serde_json::json;

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

async fn run(r: &mut Rig, text: &str) {
    r.agent.send(&r.session, text.into(), Via::Text).await.unwrap();
    let AgentEvent::TurnFinished { status, .. } = wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::TurnFinished { .. })).await else { unreachable!() };
    assert_eq!(status, TurnStatus::Completed);
}

/// A history with one long old tool result, then 40 short messages: the result is before the moving line of context.md 4.3.
async fn long_history(r: &Rig) -> String {
    let call = ToolCall { id: "old1".into(), name: "probe_a".into(), input: json!({}) };
    let long = format!("BEGIN {} END", "y".repeat(5_000));
    let mut msgs = vec![Message::user("look"), Message::assistant("", vec![call.clone()]), Message::tool_result(&call, &long, false)];
    msgs.extend((0..40).map(|i| if i % 2 == 0 { Message::user(format!("m{i}")) } else { Message::assistant("ok", vec![]) }));
    r.agent.append_external(&r.session, msgs).await.unwrap();
    long
}

#[tokio::test]
async fn a_provider_that_binds_reasoning_to_the_history_gets_old_payloads_whole() {
    // "Editing, reordering, or removing an earlier turn while keeping later ones - including deleting old tool results" invalidates
    // every later thinking block (shared/model-migration.md, breaking change 3; from documentation, not recorded).
    for append_only in [false, true] {
        let mut r = rig(vec![say("ok")], Arc::new(Mutex::new(Spans::default()))).await;
        r.model.append_only.store(append_only, Ordering::Relaxed);
        let long = long_history(&r).await;
        run(&mut r, "go on").await;
        let sent = r.model.requests.lock().unwrap()[0].clone();
        let result = sent.iter().find(|m| m.tool_call_id.as_deref() == Some("old1")).unwrap();
        if append_only {
            assert_eq!(result.content, long, "the old result goes whole: no edit of an earlier message");
        } else {
            assert!(result.content.contains("more characters of this old result are left out"), "elsewhere it is shortened as before");
        }
    }
}

/// Prices: `paid::m` costs 2 USD per million input tokens; nothing else has a price.
struct Prices;

impl Spend for Prices {
    fn caps(&self) -> Caps {
        Caps { currency: "USD".into(), ask_per_request: None, per_conversation_per_day: None, per_day: None }
    }
    fn price(&self, model_ref: &str) -> Priced {
        if model_ref == "paid::m" { Priced::Input(2_000_000) } else { Priced::Unseen(format!("no price is set for {model_ref}")) }
    }
    fn spent(&self, _conversation: &str) -> Spent {
        Spent::default()
    }
    fn answered(&self, _conversation: &str, _model_ref: &str, _usage: &Usage) -> Charge {
        Charge { micro: None, currency: "USD".into(), estimated: true }
    }
}

#[tokio::test]
async fn a_model_with_a_price_compacts_at_the_paid_line_and_one_without_at_the_usual() {
    for (model, at) in [("paid::m", 80_000), ("free::m", 160_000)] {
        let cfg = AgentConfig { model_ref: model.into(), context_tokens: 1_000_000, ..config() };
        let mut r = rig_with(ScriptedModel::new(vec![say("ok")]), Arc::new(Mutex::new(Spans::default())), cfg).await;
        r.agent.set_spend(Arc::new(Prices));
        run(&mut r, "hi").await;
        let view = r.agent.context_usage(&r.session).await.unwrap();
        assert_eq!(view.compact_at, at, "{model}: maxContextTokensPaid 100,000 or maxContextTokens 200,000, at 80 percent");
    }
}

/// Files in a temporary folder, remembered by the session as read in this order (the last is the latest).
fn files(r: &Rig, dir: &std::path::Path, names: &[(&str, String)]) -> Vec<String> {
    names
        .iter()
        .map(|(name, body)| {
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            let path = path.display().to_string();
            kagent_core::tools::seen::remember(&r.session, &path);
            path
        })
        .collect()
}

/// Two turns, a compaction by hand, a third turn: the requests of the third.
async fn compact_and_go_on(r: &mut Rig, restore: bool, before: impl FnOnce()) -> Vec<Message> {
    let config = Arc::new(Mutex::new(CompactionConfig { restore_files: restore, ..Default::default() }));
    let read = config.clone();
    r.agent.set_compaction_source(Arc::new(move || read.lock().unwrap().clone()));
    run(r, "start the work").await;
    run(r, "go on").await;
    before();
    r.agent.compact(&r.session).await.unwrap_or_else(|e| panic!("{e:?}"));
    run(r, "and now").await;
    r.model.requests.lock().unwrap().last().unwrap().clone()
}

fn restored(request: &[Message]) -> Option<String> {
    request.iter().find(|m| m.via == Via::Note && m.content.contains(RESTORE_LEAD)).map(|m| m.content.clone())
}

#[tokio::test]
async fn after_a_summary_the_named_files_are_read_again_cut_and_redacted() {
    let mut r = rig(vec![say("ok"), say("ok"), say("The summary."), say("ok")], Arc::new(Mutex::new(Spans::default()))).await;
    let dir = tempfile::tempdir().unwrap();
    let key = "Zq8Xw2Lk9Pm4Rt7Vb3Nc6Hd1Fg5Js0Ay2Ue8Io4";
    let big = format!("fn main() {{}}\n{}", "/* filler */\n".repeat(2_000));
    let paths = files(&r, dir.path(), &[("e.rs", "e".into()), ("gone.rs", "g".into()), ("d.rs", "d".into()), ("b.rs", format!("token = {key}\n")), ("a.rs", big)]);
    r.agent.set_todo(&r.session, vec![TodoItemInput { content: "finish a.rs, b.rs, gone.rs and e.rs".into(), status: None, priority: None }]).await.unwrap();
    let gone = paths[1].clone();
    let request = compact_and_go_on(&mut r, true, move || std::fs::remove_file(&gone).unwrap()).await;
    let note = restored(&request).expect("the restore note is in the first request after the summary");
    assert!(note.contains(&format!("=== {} (read again after the summary) ===", paths[4])) && note.contains(&format!("=== {} (read again", paths[3])), "{note}");
    assert!(!note.contains("gone.rs (read again"), "a file that no longer exists is skipped");
    assert!(!note.contains("e.rs (read again"), "only the three latest named files: e.rs is the fourth");
    assert!(!note.contains("d.rs (read again"), "a file no open item names is not read again");
    assert!(!note.contains(key), "a secret is redacted as in any read");
    assert!(note.contains("more characters: read_file"), "a.rs is cut at 5,000 tokens");
    assert!(note.len() < 15_000 + 2_000, "at most 5,000 tokens of a file: {}", note.len());
}

#[tokio::test]
async fn nothing_named_adds_nothing_and_the_switch_turns_it_off() {
    let mut r = rig(vec![say("ok"), say("ok"), say("The summary."), say("ok")], Arc::new(Mutex::new(Spans::default()))).await;
    let dir = tempfile::tempdir().unwrap();
    files(&r, dir.path(), &[("a.rs", "a".into())]);
    r.agent.set_todo(&r.session, vec![TodoItemInput { content: "write the report".into(), status: None, priority: None }]).await.unwrap();
    assert!(restored(&compact_and_go_on(&mut r, true, || ()).await).is_none(), "no open item names a file");

    let mut r = rig(vec![say("ok"), say("ok"), say("The summary."), say("ok")], Arc::new(Mutex::new(Spans::default()))).await;
    files(&r, dir.path(), &[("a.rs", "a".into())]);
    r.agent.set_todo(&r.session, vec![TodoItemInput { content: "finish a.rs".into(), status: None, priority: None }]).await.unwrap();
    assert!(restored(&compact_and_go_on(&mut r, false, || ()).await).is_none(), "compaction.restoreFiles off");
}
