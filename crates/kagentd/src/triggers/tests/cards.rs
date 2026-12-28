//! The cards of the runs of a trigger, on the real engine and the real broker (triggers.md section 2, rule 7).

use super::run::{ended, on, over};
use super::*;
use crate::runs::tests::{rig_with, Hang};
use crate::runs::Runs;
use crate::sections::TaskApproval;
use crate::tasks::runner::{AgentRunner, TaskRunner};
use crate::triggers::cards::DENIED;
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia};
use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::Run;
use serde_json::json;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

fn card(id: &str, session: &str) -> ApprovalRequest {
    serde_json::from_value(json!({"requestId": id, "sessionId": session, "callId": "c", "tool": "shell", "input": {}, "summary": "rm x", "reason": "", "risk": "high", "privileged": false, "canRemember": false, "ruleKey": "shell"})).unwrap()
}

struct Cards {
    runs: Arc<Runs>,
    t: Arc<Triggers>,
    events: broadcast::Sender<AgentEvent>,
    _dir: tempfile::TempDir,
}

impl Cards {
    /// The loop runs; its events are this rig's.
    async fn new() -> Cards {
        let (runs, d) = rig_with(Arc::new(Hang)).await;
        let t = over(&runs, d.path());
        let (events, _) = broadcast::channel(64);
        let runner: Arc<dyn TaskRunner> = Arc::new(AgentRunner { agent: runs.engine.agent().clone(), runs: Some(runs.engine.clone()), keeper: None, events: events.clone() });
        t.follow_cards(runner, runs.engine.clone());
        on(&t, &runs, d.path(), "plan-only");
        Cards { runs, t, events, _dir: d }
    }

    /// The run of the trigger, when its planner works.
    async fn run(&self) -> Run {
        self.t.run_ended(&ended("run_0000000a", None)).await;
        for _ in 0..500 {
            if let Some(run) = self.runs.engine.list(None).into_iter().find(|r| r.planner_session.is_some()) {
                return run;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("no planner: {:?}", self.runs.engine.list(None));
    }

    /// A card of `session` goes up; its answer, when there is one within half a second.
    async fn ask(&self, session: &str) -> Option<(ApprovalDecision, ApprovalVia)> {
        let (broker, one) = (self.runs.engine.agent().broker().clone(), card("req", session));
        let cancel = CancellationToken::new();
        let waits = { let (one, cancel) = (one.clone(), cancel.clone()); tokio::spawn(async move { broker.request_via(one, &cancel).await }) };
        while self.runs.engine.agent().broker().pending().is_empty() {
            tokio::task::yield_now().await;
        }
        self.events.send(AgentEvent::ApprovalRequested(one)).unwrap();
        let answer = tokio::time::timeout(std::time::Duration::from_millis(500), waits).await;
        cancel.cancel();
        answer.ok().map(|a| a.unwrap())
    }
}

#[tokio::test]
async fn a_card_of_a_triggers_run_is_denied_at_once_unless_the_trigger_says_wait() {
    let c = Cards::new().await;
    let run = c.run().await;
    let id = run.trigger.clone().unwrap().id;
    assert_eq!(c.t.store.get(&id).unwrap().on_approval, TaskApproval::Deny, "the default");
    let worker = run.planner_session.clone().unwrap();
    let denied = || Some((ApprovalDecision::Deny { reason: Some(DENIED.into()) }, ApprovalVia::Rule));
    for session in [&worker, &run.run_session] {
        assert_eq!(c.ask(session).await, denied(), "{session}");
    }
    assert_eq!(c.ask("somebody-else").await, None, "a conversation of the owner is asked as always");
    c.t.update(&id, &json!({"onApproval": "wait"})).await.unwrap();
    assert_eq!(c.ask(&worker).await, None, "it stands until the owner answers");
    // The trigger is deleted: nobody said that somebody is there to answer.
    c.t.delete(&id).unwrap();
    assert_eq!(c.ask(&worker).await, denied());
    c.runs.engine.stop_run(&run.id).await.unwrap();
}

#[tokio::test]
async fn a_card_that_the_loop_did_not_hear_of_is_denied_too() {
    let c = Cards::new().await;
    let run = c.run().await;
    let broker = c.runs.engine.agent().broker().clone();
    let one = card("missed", &run.planner_session.clone().unwrap());
    let waits = tokio::spawn(async move { broker.request_via(one, &CancellationToken::new()).await });
    while c.runs.engine.agent().broker().pending().is_empty() {
        tokio::task::yield_now().await;
    }
    // More events than the channel holds, without a pause in which the loop could read them.
    for _ in 0..100 {
        let _ = c.events.send(AgentEvent::ApprovalResolved { request_id: "x".into(), decision: "deny".into() });
    }
    let (_, via) = tokio::time::timeout(std::time::Duration::from_secs(5), waits).await.expect("it is answered").unwrap();
    assert_eq!(via, ApprovalVia::Rule);
    c.runs.engine.stop_run(&run.id).await.unwrap();
}
