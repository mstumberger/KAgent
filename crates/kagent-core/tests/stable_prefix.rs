//! context.md section 6.3 in the loop, with the scripted model: the declared set only grows until a compaction and is ordered by
//! name (on a window of 32,000 tokens or more), a small window keeps the set of each request, the request says where its static
//! system part ends and where the previous request ended, and the time of day comes as a stored note.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::agent::declare::Declare;
use kagent_core::agent::AgentConfig;
use kagent_core::model::ModelResponse;
use kagent_core::protocol::{AgentEvent, ToolCall, TurnStatus, Via};
use serde_json::json;

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

fn call(id: &str, name: &str) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: id.into(), name: name.into(), input: json!({}) }], ..Default::default() }
}

async fn finished(r: &mut Rig) -> TurnStatus {
    let AgentEvent::TurnFinished { status, .. } = wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::TurnFinished { .. })).await else { unreachable!() };
    status
}

async fn run(r: &mut Rig, text: &str) {
    r.agent.send(&r.session, text.into(), Via::Text).await.unwrap();
    assert_eq!(finished(r).await, TurnStatus::Completed);
}

fn cfg(window: usize) -> AgentConfig {
    AgentConfig { context_tokens: window, system_prompt: "STATIC\n".into(), session_prompt: "Today: Saturday 2026-12-12.\n".into(), ..config() }
}

/// `media` is a tool of the desktop group, which "pause the music" hints; `disk_info` is of no hinted group here.
async fn core_rig(script: Vec<ModelResponse>, window: usize) -> Rig {
    let r = rig_search_with(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), cfg(window), &["media", "disk_info"]).await;
    r.agent.set_declare_source(Arc::new(|| Declare::Core));
    r
}

#[tokio::test]
async fn the_declared_set_only_grows_is_ordered_by_name_and_a_compaction_resets_it() {
    let mut r = core_rig(vec![say("paused"), say("free"), say("The owner paused the music and asked about the disk."), say("ok")], 131_072).await;
    run(&mut r, "pause the music").await;
    run(&mut r, "how full is the disk").await;
    let declared = r.model.declared.lock().unwrap().clone();
    assert_eq!(declared[0], vec!["media", "tool_search"], "the hinted group is declared");
    assert_eq!(declared[1], declared[0], "a later message that hints nothing keeps what was declared: the prefix stays");
    let mut sorted = declared[1].clone();
    sorted.sort();
    assert_eq!(declared[1], sorted, "ordered by name");
    // A compaction starts the prefix again: the set is the request's own.
    r.agent.compact(&r.session).await.unwrap_or_else(|e| panic!("{e:?}"));
    run(&mut r, "go on").await;
    assert_eq!(r.model.declared.lock().unwrap().last().unwrap(), &vec!["tool_search".to_string()], "reset by the compaction");
}

#[tokio::test]
async fn a_window_under_32k_keeps_the_set_of_each_request() {
    let mut r = core_rig(vec![say("paused"), say("free")], 16_384).await;
    run(&mut r, "pause the music").await;
    run(&mut r, "how full is the disk").await;
    let declared = r.model.declared.lock().unwrap().clone();
    assert_eq!(declared[0], vec!["media", "tool_search"]);
    assert_eq!(declared[1], vec!["tool_search"], "a small model does not keep tools that stay");
}

#[tokio::test]
async fn the_request_says_where_the_static_system_ends_and_where_the_previous_request_ended() {
    let mut r = core_rig(vec![call("c1", "disk_info"), say("done"), say("again")], 131_072).await;
    run(&mut r, "check the disk").await;
    run(&mut r, "thanks").await;
    let layouts = r.model.layouts.lock().unwrap().clone();
    let systems = r.model.systems.lock().unwrap().clone();
    let requests = r.model.requests.lock().unwrap().clone();
    let (fixed, session) = layouts[0].split_system(&systems[0]);
    assert_eq!((fixed, session), ("STATIC\n", "Today: Saturday 2026-12-12.\n"), "block 1 the static prompt, block 2 the session's");
    assert_eq!(layouts[0].previous_end, None, "the first request of a session has none");
    assert_eq!(layouts[1].previous_end, Some(requests[0].len() - 1), "the second request knows where the first ended");
    assert_eq!(layouts[2].previous_end, Some(requests[1].len() - 1), "and the first request of the next turn too");
}

#[tokio::test]
async fn the_time_of_day_is_a_stored_note_at_the_start_of_a_turn() {
    let mut r = core_rig(vec![call("c1", "disk_info"), say("done")], 131_072).await;
    r.agent.set_clock_notes(true);
    run(&mut r, "check the disk").await;
    let requests = r.model.requests.lock().unwrap().clone();
    let clock = |m: &kagent_core::protocol::Message| m.via == Via::Note && m.content.contains("- Local time now: ");
    assert!(requests[0].last().is_some_and(clock), "the first request ends with the time note: {:?}", requests[0].last());
    assert_eq!(requests[1].iter().filter(|m| clock(m)).count(), 1, "the same note, stored, and no second one in the same turn");
    assert!(requests[1].starts_with(&requests[0]), "the note stays in the history: the next request starts with the whole first one");
    assert!(!r.model.systems.lock().unwrap()[0].contains("Local time"), "no clock in the system text");
}
