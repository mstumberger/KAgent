//! Remote access (remote.md section 9.2): a message of a Paired device to a subagent puts the subagent's calls under its signature, and with
//! its report those of the turn that reads it.

use std::sync::Arc;

use kagent_core::agent::behind::StoppedWork;
use kagent_core::agent::children::{ChildStatus, ChildView};
use kagent_core::audit::remote::{scope, RemoteOrigin};
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionMode};
use kagent_core::protocol::{TurnStatus, Via};
use serde_json::json;
use tokio::sync::Notify;

use super::common::{ProbeTool, WideProbe};
use super::rig::*;
use super::steer::gated_call;

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: "d_a".into(), name: "Pixel".into(), remote_session: Some("rs_1".into()), ..Default::default() }
}

fn wide() -> Step {
    call("probe_wide", json!({}))
}

/// The rig in `full`, with a call a phone signs.
async fn full(scripts: &[(&str, Vec<Step>)]) -> Rig {
    let spans = Arc::default();
    rig_with(scripts, PermissionMode::Full, vec![Arc::new(WideProbe(ProbeTool::mut_("probe_wide", &spans)))]).await
}

/// The window's turn started the subagent `job` and is over; the subagent is in its first request.
async fn at_work(r: &Rig, job: &str) -> ChildView {
    assert_eq!(turn(r, "go").await.status, TurnStatus::Completed);
    let child = kids(r, 1).await.remove(0);
    until(10, "the first request of the subagent", || r.model.of(job).len() == 1).await;
    child
}

async fn tells(r: &Rig, by: Option<&RemoteOrigin>, child: &ChildView, interrupt: bool) {
    scope(by.cloned(), r.agent.tell_child(None, &child.id, "do this instead", interrupt)).await.unwrap();
}

/// The card of the signed call in `session`; no yes of the phone counts without a signature.
async fn card(r: &Rig, session: &str) -> ApprovalRequest {
    until(10, "the card", || !r.agent.broker().pending().is_empty()).await;
    let card = r.agent.broker().pending().remove(0);
    assert_eq!((card.tool.as_str(), card.session_id.as_str()), ("probe_wide", session));
    assert!(!scope(Some(phone()), async { r.agent.broker().resolve_proven(&card.request_id, ApprovalDecision::AllowOnce, None) }).await);
    card
}

fn answer(r: &Rig, card: &ApprovalRequest, decision: ApprovalDecision) {
    assert!(r.agent.broker().resolve(&card.request_id, decision, ApprovalVia::Click));
}

#[tokio::test]
async fn a_subagent_a_phone_told_something_asks_and_so_does_the_turn_that_reads_its_report() {
    for by in [None, Some(phone())] {
        let release = Arc::new(Notify::new());
        let r = full(&[("parent", vec![run("job-a"), say("started"), wide(), say("read")]), ("job-a", vec![gated_call(&release, "probe_a", json!({})), wide(), say("report")])]).await;
        let child = at_work(&r, "job-a").await;
        tells(&r, by.as_ref(), &child, false).await;
        release.notify_one();
        if by.is_some() {
            let first = card(&r, &child.id).await;
            answer(&r, &first, ApprovalDecision::AllowOnce);
            wait_status(&r, &child.id, ChildStatus::Done).await;
            // The report woke the conversation: its turn is no work of the phone, and its calls are asked about.
            let second = card(&r, &r.session).await;
            assert_eq!(r.store.meta(&r.session).await.unwrap().last_turn.unwrap().started_by, None);
            answer(&r, &second, ApprovalDecision::AllowOnce);
        }
        wait_turns(&r, &r.session, 2).await;
        assert!(r.agent.broker().pending().is_empty());
        assert_eq!(results(&r, &r.session, "probe_wide").await[0].content, "probe_wide done");
    }
}

#[tokio::test]
async fn a_subagent_a_phone_interrupted_asks() {
    let r = full(&[("parent", vec![run("job-i"), say("started"), say("heard")]), ("job-i", vec![hold(), wide(), say("report")])]).await;
    let child = at_work(&r, "job-i").await;
    tells(&r, Some(&phone()), &child, true).await;
    let asked = card(&r, &child.id).await;
    answer(&r, &asked, ApprovalDecision::Deny { reason: None });
    wait_status(&r, &child.id, ChildStatus::Done).await;
}

#[tokio::test]
async fn the_words_of_a_phone_reach_a_subagent_through_the_main_agent() {
    let (lead, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let tell = call("agent_tell", json!({"name": "job-t", "text": "do this instead"}));
    let r = full(&[("parent", vec![run("job-t"), gated_call(&lead, "probe_a", json!({})), tell, say("told"), say("heard")]), ("job-t", vec![gated_call(&release, "probe_a", json!({})), wide(), say("report")])]).await;
    let started = started(&r, "go").await;
    let child = kids(&r, 1).await.remove(0);
    until(10, "both ask the model", || r.model.of("parent").len() == 2 && r.model.of("job-t").len() == 1).await;
    scope(Some(phone()), async { r.agent.send(&r.session, "tell it".into(), Via::Text).await }).await.unwrap();
    lead.notify_one();
    assert_eq!(started.wait().await.status, TurnStatus::Completed);
    release.notify_one();
    let asked = card(&r, &child.id).await;
    answer(&r, &asked, ApprovalDecision::Deny { reason: None });
    wait_status(&r, &child.id, ChildStatus::Done).await;
}

#[tokio::test]
async fn after_a_revoke_the_card_of_the_subagent_is_gone_and_its_next_signed_call_is_refused() {
    let release = Arc::new(Notify::new());
    let r = full(&[("parent", vec![run("job-r"), say("started"), say("heard")]), ("job-r", vec![gated_call(&release, "probe_a", json!({})), wide(), wide(), say("report")])]).await;
    let child = at_work(&r, "job-r").await;
    let a = phone();
    tells(&r, Some(&a), &child, false).await;
    release.notify_one();
    let asked = card(&r, &child.id).await;
    a.stay.end();
    assert_eq!(r.agent.stop_started_by(&|by| by.is_some_and(|by| by.device == a.device)).await, StoppedWork::default(), "the subagent is the window's");
    assert!(!r.agent.broker().resolve(&asked.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click));
    wait_status(&r, &child.id, ChildStatus::Done).await;
    let refused = results(&r, &child.id, "probe_wide").await;
    assert_eq!(refused.len(), 2);
    assert!(refused.iter().all(|m| m.content.contains("was revoked")), "{refused:?}");
}
