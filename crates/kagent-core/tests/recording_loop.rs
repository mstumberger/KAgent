//! agent-loop.md G.2 in the loop: a conversation records only when the owner switched it on, the file holds the requests, the
//! answers and the results, the export redacts it, and the replay of the export does what the loop did.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::model::ModelResponse;
use kagent_core::protocol::{ToolCall, Via};
use kagent_core::recording::{Recorder, WITHHELD};
use kagent_core::replay::{replay, ReplayOptions};
use serde_json::json;

fn calls(list: &[(&str, &str)]) -> ModelResponse {
    ModelResponse { tool_calls: list.iter().map(|(id, name)| ToolCall { id: (*id).into(), name: (*name).into(), input: json!({}) }).collect(), ..Default::default() }
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

#[tokio::test]
async fn a_conversation_records_only_when_switched_on_and_the_replay_of_its_export_does_what_the_loop_did() {
    let r = rig(vec![say("nothing recorded"), calls(&[("c1", "probe_a"), ("c2", "probe_b")]), say("all read, key sk-abcdef1234567890abcdef")], Arc::new(Mutex::new(Spans::default()))).await;
    let dir = tempfile::tempdir().unwrap();
    let recorder = Arc::new(Recorder::new(dir.path().join("recordings")));
    r.agent.set_recorder(recorder.clone());

    // Off by default: nothing is written, not even the folder.
    r.agent.send(&r.session, "hello".into(), Via::Text).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    assert!(!recorder.path(&r.session).exists() && !dir.path().join("recordings").exists());

    // On: the turn, the requests, the answers and the results.
    let meta = r.agent.set_record_for_tests(&r.session, true).await.unwrap();
    assert!(meta.record_for_tests && r.store.meta(&r.session).await.unwrap().record_for_tests, "kept in the meta");
    r.agent.send(&r.session, "read both probes, my key is sk-abcdef1234567890abcdef".into(), Via::Text).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    let rec = recorder.export(&r.session, "two probes", "chat", false).expect("something was recorded");
    assert_eq!(rec.turns.len(), 1);
    assert_eq!(rec.turns[0].text, WITHHELD, "the owner's words are withheld unless confirmed");
    assert_eq!(rec.steps.len(), 2, "two requests: the calls, then the answer");
    assert_eq!(rec.steps[0].declared, ["probe_a", "probe_b", "probe_c"]);
    assert!(rec.steps[0].messages.iter().any(|m| m.content == WITHHELD), "the owner's message in the request is withheld too");
    assert_eq!(rec.steps[0].results.iter().map(|x| (x.name.as_str(), x.status.as_str(), x.content.as_str())).collect::<Vec<_>>(), [("probe_a", "ok", "probe_a done"), ("probe_b", "ok", "probe_b done")]);
    assert!(rec.steps[1].response.text.contains("[removed]") && !serde_json::to_string(&rec).unwrap().contains("sk-abcdef"), "a secret never reaches the export");
    assert_eq!(rec.tools.iter().map(|t| (t.name.as_str(), t.read_only)).collect::<Vec<_>>(), [("probe_a", true), ("probe_b", true)]);

    // The replay of the export: the same calls run against stubs, the same answer.
    let report = replay(&rec, ReplayOptions::default()).await;
    assert_eq!(report.ran(), ["probe_a", "probe_b"], "{}", report.render());
    assert!(report.answer.contains("all read") && !report.exhausted);

    // Off again: what was recorded stays for the export; the next turn adds nothing.
    r.agent.set_record_for_tests(&r.session, false).await.unwrap();
    let before = std::fs::metadata(recorder.path(&r.session)).unwrap().len();
    r.model.queue.lock().unwrap().push(Ok(say("again")));
    r.agent.send(&r.session, "once more".into(), Via::Text).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    assert_eq!(std::fs::metadata(recorder.path(&r.session)).unwrap().len(), before);
    // Deleting the conversation deletes its recording.
    r.agent.delete_session(&r.session).await.unwrap();
    assert!(!recorder.path(&r.session).exists());
}
