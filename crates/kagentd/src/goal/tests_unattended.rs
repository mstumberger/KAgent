//! A goal turn is work nobody attends (session-goal.md section 6): judged as in `ask` in every permission mode, on the rig of `tests.rs`.

use std::sync::atomic::Ordering;

use kagent_core::goal::GoalState;
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::{Role, Via};
use serde_json::json;

use super::tests::{rig, rig_in, state, until, Step};
use super::*;

#[tokio::test]
async fn in_full_control_a_goal_turn_still_runs_nothing_the_owner_would_be_asked_about() {
    // With nobody there a mode that raises no card would run the call: a goal turn is judged as in `ask`, and the card is denied.
    for mode in [PermissionMode::Full, PermissionMode::Trusted] {
        let r = rig_in(mode, vec![Step::Call("danger", json!({})), Step::Call("goal_end", json!({"outcome": "blocked", "reason": "needs approval"}))]).await;
        r.goals.set(&r.session, "Do the dangerous thing", None).await.unwrap();
        until(&r, state(GoalState::Blocked)).await;
        assert_eq!(r.ran.load(Ordering::SeqCst), 0, "{mode:?}");
        let results: Vec<String> = r.agent.messages(&r.session).await.unwrap().into_iter().filter(|m| m.role == Role::Tool).map(|m| m.content).collect();
        assert!(results[0].contains(NEEDS_OWNER), "{mode:?} {results:?}");
        // The turn is over: the owner's own turn in that conversation is judged by the mode again.
        assert!(!r.agent.permissions().is_unattended(&r.session));
        r.model.0.lock().unwrap().push(Step::Call("danger", json!({})));
        r.agent.send(&r.session, "do it now".into(), Via::Text).await.unwrap();
        r.agent.wait_idle(&r.session).await;
        assert_eq!(r.ran.load(Ordering::SeqCst), 1, "{mode:?}");
    }
}

#[tokio::test]
async fn in_full_control_a_goal_turn_does_not_overwrite_a_file_inside_the_project_unasked() {
    // Full control runs a destructive call confined to the project folder without a card (full-control.md section 2.1): not in a goal turn.
    let r = rig_in(PermissionMode::Full, vec![]).await;
    let project = r.dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    r.agent.set_project(&r.session, Some(project.to_string_lossy().to_string())).await.unwrap();
    let file = project.join("main.rs").to_string_lossy().to_string();
    r.model.0.lock().unwrap().extend([Step::Call("write_file", json!({"path": file, "content": "x"})), Step::Call("goal_end", json!({"outcome": "blocked", "reason": "needs approval"}))]);
    r.goals.set(&r.session, "Rewrite the project", None).await.unwrap();
    until(&r, state(GoalState::Blocked)).await;
    assert_eq!(r.ran.load(Ordering::SeqCst), 0);
    // His own turn there: the same call runs without a card, as full control has it.
    r.model.0.lock().unwrap().push(Step::Call("write_file", json!({"path": file, "content": "x"})));
    r.agent.send(&r.session, "do it now".into(), Via::Text).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    assert_eq!(r.ran.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_goal_turn_cannot_leave_work_that_runs_later() {
    for mode in [PermissionMode::Full, PermissionMode::Ask] {
        let r = rig_in(mode, vec![Step::Call("later", json!({})), Step::Call("goal_end", json!({"outcome": "blocked", "reason": "needs approval"}))]).await;
        r.goals.set(&r.session, "Plan the week", None).await.unwrap();
        until(&r, state(GoalState::Blocked)).await;
        assert_eq!(r.ran.load(Ordering::SeqCst), 0, "{mode:?}");
        let results: Vec<String> = r.agent.messages(&r.session).await.unwrap().into_iter().filter(|m| m.role == Role::Tool).map(|m| m.content).collect();
        assert!(results[0].contains(NEEDS_OWNER), "{mode:?} {results:?}");
    }
}

#[tokio::test]
async fn a_goal_turn_that_ends_after_the_owners_resume_does_not_pause_the_goal_again() {
    let r = rig(vec![Step::Hold]).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    until(&r, |g| g.in_turn).await;
    // Pause and Resume at once: the cancelled turn has not unwound when the goal is active again.
    r.model.0.lock().unwrap().push(Step::Call("goal_end", json!({"outcome": "done", "reason": "ok"})));
    assert!(r.goals.pause(&r.session, "paused by the owner").await.unwrap());
    r.goals.resume(&r.session, None).await.unwrap();
    assert_eq!(until(&r, |g| g.state != GoalState::Active && !g.in_turn).await.state, GoalState::Done, "the work went on and ended by itself");
}
