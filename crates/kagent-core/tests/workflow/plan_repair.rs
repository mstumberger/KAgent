//! The plan sent back for repair, rejected and edited; a malformed verdict (moved from main.rs).

use super::*;

#[tokio::test]
async fn a_malformed_plan_is_sent_back_once_to_the_same_planner() {
    let w = wf().await;
    w.model.script(PLAN, vec![say("I would do it in steps."), plan(&[("T1", &[], &[])])]);
    let run = w.start("plan-only", GOAL).await;
    let run = w.until_state(&run.id, RunState::AwaitingApproval).await;
    assert_eq!(run.tasks.len(), 1);
    let seen = w.model.of(PLAN);
    assert_eq!(seen.len(), 2);
    assert!(seen[1].users.last().unwrap().contains("no JSON object") && seen[1].users.last().unwrap().contains("Fix every problem above"), "{:?}", seen[1].users);
    assert_eq!(w.workers(&run.id).len(), 1, "the same planner session");
    // The first request is free and has tools; the repair pass is held to the plan's schema and declares none.
    assert!(seen[0].schema.is_none() && !seen[0].tools.is_empty(), "{:?}", seen[0]);
    assert_eq!(seen[1].schema, Some(kagent_core::workflow::plan::schema()));
    assert!(seen[1].tools.is_empty(), "{:?}", seen[1].tools);
}

#[tokio::test]
async fn a_plan_with_a_trailing_sentence_needs_no_repair() {
    let w = wf().await;
    let Step::Say(r) = plan(&[("T1", &[], &[])]) else { unreachable!() };
    w.model.script(PLAN, vec![say(&format!("{}\nHope this helps!", r.text))]);
    let run = w.start("plan-only", GOAL).await;
    let run = w.until_state(&run.id, RunState::AwaitingApproval).await;
    assert_eq!((run.tasks.len(), w.model.of(PLAN).len()), (1, 1), "one request, no repair");
}

#[tokio::test]
async fn a_later_turn_of_the_planner_is_free_again_after_the_repair() {
    let w = wf().await;
    w.model.script(PLAN, vec![say("no plan"), plan(&[("T1", &[], &[])]), plan(&[("T2", &[], &[])])]);
    let run = w.start("plan-only", GOAL).await;
    let run = w.until_state(&run.id, RunState::AwaitingApproval).await;
    w.engine.reject_plan(&run.id, "make it T2").unwrap();
    until(10, "the second plan", || w.model.of(PLAN).len() == 3).await;
    let seen = w.model.of(PLAN);
    assert!(seen[2].schema.is_none() && !seen[2].tools.is_empty(), "free again: {:?}", seen[2]);
}

#[tokio::test]
async fn a_plan_that_is_malformed_twice_fails_the_run() {
    let w = wf().await;
    w.model.script(PLAN, vec![say("no plan"), say("```json\n{\"summary\":\"s\",\"tasks\":[{\"id\":\"a\",\"title\":\"t\",\"done_when\":[\"x\"],\"depends_on\":[\"zz\"]}]}\n```")]);
    let run = w.start("plan-only", GOAL).await;
    let run = w.until_state(&run.id, RunState::Failed).await;
    assert_eq!(run.reason, "the planner did not return a valid plan: tasks[0].depends_on: no task `zz`");
    assert_eq!(w.model.of(PLAN).len(), 2, "sent back once, not twice");
}

#[tokio::test]
async fn a_rejected_plan_goes_back_with_the_reason_and_three_rejections_stop_the_run() {
    let w = wf().await;
    w.model.script(PLAN, vec![plan(&[("T1", &[], &[])]), plan(&[("T1", &[], &[]), ("T2", &[], &[])]), plan(&[("T9", &[], &[])])]);
    let id = w.start("plan-only", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    assert!(w.engine.reject_plan(&id, "  ").is_err(), "a reason is needed");
    w.engine.reject_plan(&id, "split it in two").unwrap();
    until(10, "the second plan", || w.run(&id).state == RunState::AwaitingApproval && w.run(&id).tasks.len() == 2).await;
    assert!(w.model.of(PLAN)[1].users.last().unwrap().contains("The owner rejected your plan: split it in two"));
    assert_eq!(w.workers(&id).len(), 1, "the same planner session");
    w.engine.reject_plan(&id, "no").unwrap();
    until(10, "the third plan", || w.run(&id).state == RunState::AwaitingApproval && w.run(&id).tasks.len() == 1 && w.run(&id).tasks[0].id == "T9").await;
    w.engine.reject_plan(&id, "still no").unwrap();
    let run = w.until_state(&id, RunState::Stopped).await;
    assert_eq!(run.reason, "plan rejected 3 times");
}

#[tokio::test]
async fn the_owner_edits_the_plan_before_approving() {
    let w = wf().await;
    w.model.script("Implement T2: Renamed", vec![say("ok")]);
    w.model.script("Review T2: Renamed", vec![pass()]);
    let id = planned(&w, &[("T1", &[], &[]), ("T2", &[], &[])]).await;
    assert!(w.engine.approve_plan(&id, Some(vec![TaskEdit { id: "T9".into(), title: None, class: None, assignee: None }])).is_err());
    w.engine.approve_plan(&id, Some(vec![TaskEdit { id: "T2".into(), title: Some("Renamed".into()), class: None, assignee: None }])).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.tasks.len(), 1);
    assert_eq!(run.tasks[0].title, "Renamed");
    let saved: kagent_core::workflow::model::PlanDoc = serde_json::from_slice(&std::fs::read(w.dir.path().join(format!("runs/{id}/plan.json"))).unwrap()).unwrap();
    assert_eq!(saved.tasks.len(), 1, "the edited plan is the one stored");
}

#[tokio::test]
async fn a_malformed_verdict_is_sent_back_once_and_a_second_one_fails_the_task() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("done")]);
    w.model.script("Review T1: Title T1", vec![say("fine I guess"), pass()]);
    let id = planned(&w, &[("T1", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_state(&id, RunState::Done).await;
    assert!(w.model.of("Review T1: Title T1")[1].users.last().unwrap().contains("Your review could not be used"));

    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("done")]);
    w.model.script("Review T1: Title T1", vec![say("no"), say("```json\n{\"verdict\":\"pass\",\"findings\":[]}\n```")]);
    let id = planned(&w, &[("T1", &[], &[])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.tasks[0].error.starts_with("the reviewer did not return a valid review"), "{}", run.tasks[0].error);
}
