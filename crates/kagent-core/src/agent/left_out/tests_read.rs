//! context.md section 10: reading the list of a conversation: a file that is not there, one that cannot be read, one of a newer
//! build, and the first load by two readers at once.

use std::future::Future;
use std::task::Poll;

use super::tests::{agent_over, call, declared, off, rig, Rig};
use super::LEFT_OUT;
use crate::protocol::ToolCallStatus;
use crate::session::SessionOrigin;
use serde_json::{json, Value};

fn meta_path(r: &Rig, id: &str) -> std::path::PathBuf {
    r.dir.path().join(format!("{id}.meta.json"))
}

async fn child_of(r: &Rig) -> String {
    r.agent.store().create_with("job", SessionOrigin::Subagent, Some(r.session.clone())).await.unwrap().id
}

#[tokio::test]
async fn a_parent_that_cannot_be_read_refuses_every_call_and_a_missing_one_none() {
    let r = rig().await;
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    let child = child_of(&r).await;
    let path = meta_path(&r, &r.session);
    let good = std::fs::read(&path).unwrap();
    // Another daemon: nothing of the parent is known yet.
    std::fs::write(&path, b"{ not json").unwrap();
    let agent = agent_over(r.dir.path(), &r.ran, &r.requests);
    for (turn, name) in [("t1", "web_fetch"), ("t2", "read_file"), ("live", "read_file")] {
        let (text, status) = call(&agent, &child, turn, name, json!({})).await;
        assert!(status == ToolCallStatus::Denied && text.contains("could not be read"), "{name}: {text}");
        assert!(!text.contains(r.dir.path().to_str().unwrap()), "no path of the machine: {text}");
    }
    assert!(r.ran.lock().unwrap().is_empty(), "nothing ran");
    // Read again at the next call: the file is whole again, and its list holds.
    std::fs::write(&path, good).unwrap();
    assert_eq!(call(&agent, &child, "t3", "web_fetch", json!({})).await.0, LEFT_OUT);
    assert_eq!(call(&agent, &child, "t4", "read_file", json!({})).await.1, ToolCallStatus::Ok);
    // A parent that was removed leaves nothing out.
    std::fs::remove_file(&path).unwrap();
    let agent = agent_over(r.dir.path(), &r.ran, &r.requests);
    assert_eq!(call(&agent, &child, "t5", "web_fetch", json!({})).await.1, ToolCallStatus::Ok);
}

#[tokio::test]
async fn a_key_of_a_newer_build_neither_hides_the_conversation_nor_the_lists_it_has() {
    let r = rig().await;
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    let path = meta_path(&r, &r.session);
    let mut meta: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    meta["contextOff"]["pictures"] = json!(["cat"]);
    std::fs::write(&path, meta.to_string()).unwrap();
    let agent = agent_over(r.dir.path(), &r.ran, &r.requests);
    assert_eq!(agent.store().list().await.unwrap().len(), 1, "it is still in the list");
    agent.messages(&r.session).await.unwrap();
    assert!(!declared(&agent, &r.session).contains(&"web_fetch".to_string()));
    assert_eq!(call(&agent, &r.session, "t", "web_fetch", json!({})).await.0, LEFT_OUT);
}

/// Whoever finds the conversation loaded finds its list loaded too: the first load is stopped at each of its waits.
#[tokio::test]
async fn a_conversation_is_never_there_before_its_list_is() {
    let r = rig().await;
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    let child = child_of(&r).await;
    let agent = agent_over(r.dir.path(), &r.ran, &r.requests);
    let mut load = Box::pin(agent.state(&child));
    let mut seen = 0;
    std::future::poll_fn(|cx| {
        let done = load.as_mut().poll(cx).is_ready();
        if agent.sessions.lock().unwrap().contains_key(&child) {
            seen += 1;
            assert!(agent.left_out(&child).hides_tool("shell"), "loaded without what its parent leaves out");
        }
        if done { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
    assert!(seen > 0);
}
