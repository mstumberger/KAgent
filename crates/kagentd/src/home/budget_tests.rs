//! The count of section 6.6 is the conversation's: a subagent's `act` counts against the conversation that started it and its owner
//! turns, so a model that starts N subagents does not get N times `home.maxActsPerTurn` on the devices of `home.unattended`.

use kagent_core::model::{CallSource, CALL_SOURCE};
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::ToolCallStatus;
use kagent_core::session::SessionOrigin;
use kagent_core::tool::PrivilegeMethod;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::agent_tests::{act, world, World};

const BUDGET: &str = "home.maxActsPerTurn";

/// One `act` in session `s` as a call of `source`; the status and the text.
async fn run(w: &World, source: CallSource, s: &str, id: &str) -> (ToolCallStatus, String) {
    let (a, s, call) = (w.agent.clone(), s.to_string(), act(id, &["light.kitchen"], "turn_on"));
    let (msg, status) = CALL_SOURCE.scope(source, async move { a.execute_call(&s, "turn", &call, &CancellationToken::new(), PrivilegeMethod::None).await }).await;
    (status, msg.content)
}

/// The world with `light.kitchen` on the owner's list for unattended places, and a subagent session of its conversation.
async fn setup() -> (World, String) {
    let w = world(true, PermissionMode::Full, vec![]).await;
    w.r.settings.write().unwrap().patch(json!({"home": {"unattended": ["light.kitchen"]}})).unwrap();
    let child = subagent(&w).await;
    (w, child)
}

async fn subagent(w: &World) -> String {
    w.agent.store().create_with("job", SessionOrigin::Subagent, Some(w.session.clone())).await.unwrap().id
}

async fn use_the_parents_ten(w: &World) {
    for i in 0..10 {
        let (status, text) = run(w, CallSource::Chat, &w.session, &format!("p{i}")).await;
        assert_eq!(status, ToolCallStatus::Ok, "action {i} of the parent: {text}");
    }
    assert_eq!(w.posts().len(), 10);
}

#[tokio::test]
async fn a_subagent_is_refused_once_its_conversation_used_the_count_and_nothing_is_sent() {
    let (w, child) = setup().await;
    use_the_parents_ten(&w).await;
    let (status, text) = run(&w, CallSource::Subagent, &child, "c1").await;
    assert!(status != ToolCallStatus::Ok && text.contains(BUDGET) && text.contains("Nothing was sent"), "{status:?}: {text}");
    assert_eq!(w.posts().len(), 10, "nothing more reached Home Assistant");
    // A scheduled task has no parent: its own count.
    let task = w.agent.store().create_with("Task: lights", SessionOrigin::Task, None).await.unwrap().id;
    let (status, text) = run(&w, CallSource::Task, &task, "t1").await;
    assert_eq!(status, ToolCallStatus::Ok, "a task counts for itself: {text}");
}

#[tokio::test]
async fn two_subagents_of_one_conversation_share_one_count() {
    let (w, first) = setup().await;
    let second = subagent(&w).await;
    for i in 0..5 {
        assert_eq!(run(&w, CallSource::Subagent, &first, &format!("a{i}")).await.0, ToolCallStatus::Ok);
        assert_eq!(run(&w, CallSource::Subagent, &second, &format!("b{i}")).await.0, ToolCallStatus::Ok);
    }
    for (source, s, id) in [(CallSource::Subagent, &first, "a10"), (CallSource::Subagent, &second, "b10"), (CallSource::Chat, &w.session, "p10")] {
        let (status, text) = run(&w, source, s, id).await;
        assert!(status != ToolCallStatus::Ok && text.contains(BUDGET), "the 11th action of the conversation ({id}): {text}");
    }
    assert_eq!(w.posts().len(), 10);
}

#[tokio::test]
async fn the_owners_next_message_in_the_conversation_starts_its_subagents_count_again() {
    let (w, child) = setup().await;
    use_the_parents_ten(&w).await;
    assert!(run(&w, CallSource::Subagent, &child, "c1").await.1.contains(BUDGET));
    kagent_core::tools::message::owner_turn(&child);
    assert!(run(&w, CallSource::Subagent, &child, "c2").await.1.contains(BUDGET), "a turn counted in the child itself does not reset the conversation");
    kagent_core::tools::message::owner_turn(&w.session);
    let (status, text) = run(&w, CallSource::Subagent, &child, "c3").await;
    assert_eq!(status, ToolCallStatus::Ok, "the owner wrote in the conversation: {text}");
    assert_eq!(w.posts().len(), 11);
}
