//! More of the goal's tests (session-goal.md section 13): Stop all after a restart, the audit records, a fork.

use std::sync::atomic::Ordering;

use kagent_core::goal::GoalState;
use kagent_core::protocol::Via;
use serde_json::Value;

use super::tests::*;
use super::*;

#[tokio::test]
async fn stop_all_in_the_wait_after_a_restart_pauses_an_idle_goal() {
    let mut r = rig(vec![]).await;
    Arc::get_mut(&mut r.goals).unwrap().restart_gap = Duration::from_millis(300);
    let goal = Goal { text: "Sort".into(), state: GoalState::Active, turns: 1, max_turns: 5, in_turn: false, reason: None, set_at: chrono::Utc::now(), ended_at: None };
    r.agent.change_goal(&r.session, |at| at.replace(goal).is_none()).await.unwrap();
    r.goals.recover().await;
    r.goals.stop_all();
    assert_eq!(until(&r, state(GoalState::Paused)).await.reason.as_deref(), Some(STOPPED));
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The wait is over: no goal turn started.
    let after = r.agent.goal(&r.session).await.unwrap().unwrap();
    assert_eq!((after.state, after.turns, r.model.1.load(Ordering::SeqCst), goal_turns(&r).await.len()), (GoalState::Paused, 1, 0, 0));
}

#[tokio::test]
async fn pause_resume_and_remove_are_in_the_audit_log_without_the_goals_text() {
    let r = rig(vec![Step::Hold, Step::Hold]).await;
    r.goals.set(&r.session, "Sort the secret photos", None).await.unwrap();
    until(&r, |g| g.in_turn).await;
    r.goals.pause_by_owner(&r.session).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    until(&r, state(GoalState::Paused)).await;
    r.goals.resume(&r.session, Some(12)).await.unwrap();
    until(&r, |g| g.in_turn).await;
    r.goals.remove(&r.session).await.unwrap();
    let log = std::fs::read_to_string(r.dir.path().join("audit.jsonl")).unwrap();
    let acts: Vec<String> = log.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| v.pointer("/data/goal").or(v.pointer("/goal")).and_then(Value::as_str).map(String::from)).collect();
    // "end" is the driver's record of the cancelled goal turn.
    assert_eq!(acts.iter().filter(|a| *a != "end").collect::<Vec<_>>(), ["set", "pause", "resume", "remove"], "{log}");
    assert!(log.contains("\"maxTurns\":12") && log.contains(BY_OWNER) && !log.contains("secret photos"), "{log}");
}

#[tokio::test]
async fn a_fork_of_a_conversation_has_no_goal() {
    let r = rig(vec![Step::Say, Step::Hold]).await;
    r.agent.send_with(&r.session, "hello".into(), Via::Text, kagent_core::agent::TurnOpts { by_owner: true, ..Default::default() }).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    until(&r, |g| g.in_turn).await;
    let fork = r.agent.store().fork(&r.session, "a fork", 1, false).await.unwrap();
    assert_eq!(fork.goal, None);
    assert_eq!(r.agent.store().meta(&fork.id).await.unwrap().goal, None);
}
