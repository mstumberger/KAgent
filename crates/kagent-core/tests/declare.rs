//! agent-loop.md section D in the loop, with the scripted model: `core` declares the core set and what was found, a tool that is
//! not declared can still be called by its exact name (and asks like any call), and a tool whose group is off is refused.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::agent::declare::Declare;
use kagent_core::model::ModelResponse;
use kagent_core::protocol::{AgentEvent, ToolCall, ToolCallStatus, TurnStatus};
use serde_json::json;

fn calls(list: &[(&str, &str, serde_json::Value)]) -> ModelResponse {
    ModelResponse { tool_calls: list.iter().map(|(id, name, input)| ToolCall { id: (*id).into(), name: (*name).into(), input: input.clone() }).collect(), ..Default::default() }
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

async fn finished(r: &mut Rig) -> TurnStatus {
    let AgentEvent::TurnFinished { status, .. } = wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::TurnFinished { .. })).await else { unreachable!() };
    status
}

async fn core_rig(script: Vec<ModelResponse>) -> Rig {
    let r = rig_search(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), config()).await;
    r.agent.set_declare_source(Arc::new(|| Declare::Core));
    r
}

#[tokio::test]
async fn core_declares_the_search_tool_and_what_it_found_for_the_rest_of_the_turn_and_the_next_turns() {
    let mut r = core_rig(vec![
        calls(&[("1", "tool_search", json!({"query": "probe_a", "limit": 1}))]),
        calls(&[("2", "probe_a", json!({}))]),
        say("done"),
        say("again"),
    ])
    .await;
    r.agent.send(&r.session, "use the probe".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    let declared = r.model.declared.lock().unwrap().clone();
    assert_eq!(declared[0], vec!["tool_search"], "only the core tools that exist: the probes are not core");
    assert_eq!(declared[1], vec!["probe_a", "tool_search"], "found tools are declared from the next request of the same turn");
    // The result of the search names the tool and says it is declared.
    let found = r.agent.messages(&r.session).await.unwrap().into_iter().find(|m| m.content.contains("found and declared")).unwrap();
    assert!(found.content.contains("- probe_a (other): probe"), "{}", found.content);

    r.agent.send(&r.session, "and once more".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    assert_eq!(r.model.declared.lock().unwrap()[3], vec!["probe_a", "tool_search"], "a found tool stays declared in the next turn");
    assert_eq!(r.agent.found(&r.session), vec!["probe_a"]);
}

#[tokio::test]
async fn all_declares_everything_as_before() {
    let r = rig_search(ScriptedModel::new(vec![say("hi")]), Arc::new(Mutex::new(Spans::default())), config()).await;
    let mut r = r;
    r.agent.send(&r.session, "hello".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    assert_eq!(r.model.declared.lock().unwrap()[0], vec!["probe_a", "probe_b", "probe_c", "tool_search"]);
}

#[tokio::test]
async fn a_tool_that_is_not_declared_is_still_looked_up_and_asked_about_and_then_counts_as_found() {
    let mut r = core_rig(vec![calls(&[("1", "probe_c", json!({}))]), say("done")]).await;
    r.agent.send(&r.session, "change something".into(), Default::default()).await.unwrap();
    // probe_c is not declared (core), exists and changes something: the call asks like any call.
    let AgentEvent::ApprovalRequested(request) = wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::ApprovalRequested { .. })).await else { unreachable!() };
    assert_eq!(request.tool, "probe_c");
    r.broker.resolve(&request.request_id, kagent_core::permission::ApprovalDecision::AllowOnce, kagent_core::permission::ApprovalVia::Click);
    let ran = wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::ToolCallFinished { .. })).await;
    let AgentEvent::ToolCallFinished { status, output, .. } = ran else { unreachable!() };
    assert_eq!((status, output.as_str()), (ToolCallStatus::Ok, "probe_c done"));
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    assert!(!r.model.declared.lock().unwrap()[0].contains(&"probe_c".to_string()));
    assert!(r.model.declared.lock().unwrap()[1].contains(&"probe_c".to_string()), "called by name: declared from the next request");
}

#[tokio::test]
async fn a_tool_that_is_switched_off_is_refused_declared_or_not() {
    let mut r = core_rig(vec![calls(&[("1", "probe_a", json!({}))]), say("done")]).await;
    // Only the `agent` group (where tool_search is) is on: the probes are in no enabled group.
    r.agent.set_tool_groups(Some(vec!["agent".into()]));
    r.agent.send(&r.session, "go".into(), Default::default()).await.unwrap();
    let AgentEvent::ToolCallFinished { status, output, .. } = wait_event(&mut r.events, 30, |e| matches!(e, AgentEvent::ToolCallFinished { .. })).await else { unreachable!() };
    assert_eq!(status, ToolCallStatus::Denied);
    assert!(output.contains("is disabled"), "{output}");
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
}

#[tokio::test]
async fn a_hinted_group_is_declared_and_a_search_for_nothing_says_so() {
    let mut r = core_rig(vec![calls(&[("1", "tool_search", json!({"query": "zzzz"}))]), calls(&[("2", "tool_search", json!({}))]), say("ok")]).await;
    r.agent.send(&r.session, "hello".into(), Default::default()).await.unwrap();
    assert_eq!(finished(&mut r).await, TurnStatus::Completed);
    let messages = r.agent.messages(&r.session).await.unwrap();
    assert!(messages.iter().any(|m| m.content.starts_with("No tool matches \"zzzz\"")), "{messages:?}");
    assert!(messages.iter().any(|m| m.content.starts_with("Tool groups: ")));
}

#[tokio::test]
async fn read_text_is_refused_when_the_media_group_is_off() {
    let r = core_rig(vec![]).await;
    r.agent.set_tool_groups(Some(vec!["web".into()]));
    assert!(!r.agent.tool_enabled("read_text"), "the loop checks this before it runs any tool (calls.rs): a tool of an off group is refused");
    r.agent.set_tool_groups(Some(vec!["media".into()]));
    assert!(r.agent.tool_enabled("read_text"));
    r.agent.set_tool_groups(None);
    assert!(r.agent.tool_enabled("read_text"), "no restriction: every group is on");
}

/// network-guard.md section 11: the read-only network tools are in the group `network`; with it off the loop refuses them.
#[tokio::test]
async fn the_network_tools_are_refused_when_the_network_group_is_off() {
    let r = core_rig(vec![]).await;
    for tool in ["network_now", "network_threats", "network_device", "network_blocks", "dns_queries"] {
        assert_eq!(kagent_core::tools::group_of(tool), "network", "{tool}");
        r.agent.set_tool_groups(Some(vec!["router".into(), "web".into()]));
        assert!(!r.agent.tool_enabled(tool), "{tool} is refused with the group off");
        r.agent.set_tool_groups(Some(vec!["network".into()]));
        assert!(r.agent.tool_enabled(tool), "{tool}");
    }
}
