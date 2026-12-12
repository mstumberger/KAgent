//! routes.md section 12.3: every model request made for a session carries its folder (`CALL_PROJECT`), so the provider layer can apply
//! the project's rule: the Brain's requests, the title, the description of an image, a compaction by hand and a subagent's requests.
//! The folder is read before each request: a conversation moved mid-turn is under its new folder from the next request on.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::agent::children::{ChildRequest, Profile};
use kagent_core::agent::vision::VisionPlan;
use kagent_core::agent::{SendOutcome, TurnOpts};
use kagent_core::model::{ModelResponse, CALL_PROJECT};
use kagent_core::protocol::{AgentEvent, Message, Via};

fn text(t: &str) -> Result<ModelResponse, String> {
    Ok(ModelResponse { text: t.into(), ..Default::default() })
}

fn png() -> Vec<u8> {
    let img = image::RgbImage::from_fn(20, 20, |x, _| if x % 4 < 2 { image::Rgb([0, 0, 0]) } else { image::Rgb([255, 255, 255]) });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

async fn turn(r: &Rig, session: &str, input: &str, images: Vec<kagent_core::protocol::ImageRef>) {
    match r.agent.send_with(session, input.into(), Via::Text, TurnOpts { images, ..Default::default() }).await.unwrap() {
        SendOutcome::Started { handle, .. } => {
            handle.wait().await;
        }
        SendOutcome::Queued => panic!("nothing runs"),
    }
}

#[tokio::test]
async fn the_turn_the_title_an_image_and_a_compaction_by_hand_carry_the_sessions_folder() {
    let script: Vec<_> = ["answer", "Disk usage title", "a dialog", "two", "SUMMARY", "spare", "spare"].iter().map(|t| text(t)).collect();
    let r = rig_with(ScriptedModel::scripted(script), Arc::new(Mutex::new(Spans::default())), config()).await;
    let meta = r.store.create("New session").await.unwrap();
    r.agent.set_project(&meta.id, Some("/w/acme".into())).await.unwrap();
    // The Brain's request and the title, which runs in a task of its own.
    turn(&r, &meta.id, "why is my disk so full today", vec![]).await;
    for _ in 0..100 {
        if r.model.projects.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // An image the Brain cannot read: the vision model describes it.
    r.agent.set_vision_source(Arc::new(|_| VisionPlan { brain_reads: false, describer: Some("vis::m".into()) }));
    let image = r.store.put_image(&meta.id, png()).await.unwrap();
    turn(&r, &meta.id, "and this?", vec![image]).await;
    // A compaction by hand, outside any turn.
    r.agent.compact(&meta.id).await.unwrap();
    let systems = r.model.systems.lock().unwrap().clone();
    let projects = r.model.projects.lock().unwrap().clone();
    assert_eq!(projects.len(), 5, "{systems:?}");
    assert!(projects.iter().all(|p| p.as_deref() == Some("/w/acme")), "{projects:?}");
    assert!(systems.iter().any(|s| s.starts_with("You name conversations")), "the title was one of them");
    let refs: Vec<String> = r.model.model_refs.lock().unwrap().iter().map(|(m, _)| m.clone()).collect();
    assert!(refs.contains(&"vis::m".to_string()), "the vision model was one of them: {refs:?}");
    assert!(systems.iter().any(|s| s.contains("summar")), "the summary was one of them");
}

#[tokio::test]
async fn a_session_with_no_folder_carries_none_and_a_scope_outside_is_replaced_by_the_sessions() {
    let r = rig_with(ScriptedModel::scripted(vec![text("one"), text("two")]), Arc::new(Mutex::new(Spans::default())), config()).await;
    r.agent.send(&r.session, "hello".into(), Via::Text).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    // A caller's scope does not leak into a session that has its own (empty) folder.
    let agent = r.agent.clone();
    let session = r.session.clone();
    CALL_PROJECT.scope(Some("/w/other".into()), async move { agent.send(&session, "again".into(), Via::Text).await.unwrap() }).await;
    r.agent.wait_idle(&r.session).await;
    assert_eq!(*r.model.projects.lock().unwrap(), [None, None]);
}

#[tokio::test]
async fn a_conversation_moved_during_a_turn_is_under_its_new_folder_from_the_next_request() {
    let script = vec![Ok(ModelResponse { tool_calls: vec![call("c1", "probe_a")], ..Default::default() }), text("done")];
    let mut r = rig_with(ScriptedModel::scripted(script), Arc::new(Mutex::new(Spans::default())), config()).await;
    r.agent.send(&r.session, "look".into(), Via::Text).await.unwrap();
    // The probe sleeps 150 ms: the owner moves the conversation while it runs.
    wait_event(&mut r.events, 10, |e| matches!(e, AgentEvent::ToolCallStarted { .. })).await;
    r.agent.set_project(&r.session, Some("/w/acme".into())).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    assert_eq!(*r.model.projects.lock().unwrap(), [None, Some("/w/acme".to_string())]);
}

#[tokio::test]
async fn a_subagent_carries_the_folder_of_the_session_that_started_it() {
    let r = rig_with(ScriptedModel::scripted(vec![text("child answer"), text("spare")]), Arc::new(Mutex::new(Spans::default())), config()).await;
    r.agent.set_project(&r.session, Some("/w/acme".into())).await.unwrap();
    r.store.append(&r.session, &[Message::user("start")]).await.unwrap();
    let view = r.agent.start_child(ChildRequest { parent: r.session.clone(), description: "look".into(), prompt: "look around".into(), profile: Profile::general(), model: None, worker: false, no_digest: false, strong: None }).await.unwrap();
    r.agent.wait_idle(&view.id).await;
    assert_eq!(r.model.projects.lock().unwrap().first().cloned().flatten().as_deref(), Some("/w/acme"));
}

#[tokio::test]
async fn a_refusal_by_the_rule_ends_the_turn_and_is_never_read_as_a_busy_provider() {
    // routes.md section 12.6: the sentence holds an address whose port looks like a 503; it is not retried, compacted or moved on.
    let refusal = "not sent: project acme allows only local providers; m is at R (http://remote.test:50329/v1)";
    let mut cfg = config();
    cfg.fallback_model_ref = "fake::fallback".into();
    let r = rig_with(ScriptedModel::scripted(vec![Err(refusal.into()), text("from the fallback")]), Arc::new(Mutex::new(Spans::default())), cfg).await;
    r.agent.send(&r.session, "hello".into(), Via::Text).await.unwrap();
    let end = r.agent.wait_idle(&r.session).await;
    assert_eq!(end.error.as_deref(), Some(refusal));
    assert_eq!(r.model.model_refs.lock().unwrap().len(), 1, "no fallback, no compaction, no retry");
    assert!(kagent_core::model::is_rule_refusal(refusal) && !kagent_core::model::is_rule_refusal("provider error 503: busy"));
}
