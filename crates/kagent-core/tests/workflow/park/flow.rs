//! A flow's started run that is parked, over a restart (flows.md section 2.5): it is paused with its flow, and no timer of it starts again.

use kagent_core::workflow::flow::{FlowBy, FlowDefinition, FlowStart, Known};

use super::*;

const FLOW: &str = "name: f\ndescription: d\nbudget:\n  run: {requests: 50}\nnodes:\n  - {id: start, kind: start}\n  - {id: sub, kind: workflow, workflow: implement-review, goal: \"{{input.goal}}\"}\n  - {id: done, kind: end, result: ok}\nedges:\n  - {from: start, to: sub}\n  - {from: sub, to: done}\n";

#[tokio::test]
async fn a_parked_run_of_a_flow_waits_for_the_owner_after_a_restart() {
    let w = routed(Some("12:00:00")).await;
    let lookup = definitions(w.defs.clone());
    w.engine.set_flows(Arc::new(move |name: &str| FlowDefinition::parse(FLOW, name, &Known { profile: &known_profile, workflow: &|n: &str| lookup(n), tool: &|_, _| None, skill: &|_| true })));
    w.model.script("Implement T1: g", vec![fail("429 quota exceeded"), say("T1 done after the reset")]);
    w.model.script("Review T1: g", vec![pass()]);
    let id = w.engine.start_flow(FlowStart { flow: "f".into(), project: w.project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, by: FlowBy::Hand }).await.unwrap().id;
    let sub = || w.engine.list(None).into_iter().find(|r| r.parent_run.as_deref() == Some(&id));
    until(10, "the started run is parked", || sub().is_some_and(|r| r.state == RunState::Parked)).await;
    let sub = sub().unwrap().id;
    // The reset has passed: a driver of the parked run would go on at once.
    let second = restarted(&w, &Arc::new(Mutex::new(hm("12:01:30"))));
    for run in [&id, &sub] {
        let run = second.get(run).unwrap();
        assert_eq!((run.state, run.reason.as_str()), (RunState::Paused, "the daemon restarted"));
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((second.get(&sub).unwrap().state, w.model.of("Implement T1: g").len()), (RunState::Paused, 1), "nothing goes on by itself");
    second.continue_run(&id).await.unwrap();
    until(10, "both go on", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
    assert_eq!((second.get(&sub).unwrap().state, second.list(None).len()), (RunState::Done, 2), "the same run");
}
