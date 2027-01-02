//! A goal turn is work nobody attends (session-goal.md section 6): judged as in `ask` in every permission mode, on the rig of `tests.rs`.

use std::sync::atomic::Ordering;

use kagent_core::goal::GoalState;
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::{Role, Via};
use serde_json::json;

use super::tests::{held, rig, rig_in, state, until, Step};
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
        r.agent.send_with(&r.session, "do it now".into(), Via::Text, kagent_core::agent::TurnOpts { by_owner: true, ..Default::default() }).await.unwrap();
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
    r.agent.send_with(&r.session, "do it now".into(), Via::Text, kagent_core::agent::TurnOpts { by_owner: true, ..Default::default() }).await.unwrap();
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
    held(&r).await;
    // Pause and Resume at once: the cancelled turn has not unwound when the goal is active again.
    r.model.0.lock().unwrap().push(Step::Call("goal_end", json!({"outcome": "done", "reason": "ok"})));
    assert!(r.goals.pause(&r.session, "paused by the owner").await.unwrap());
    r.goals.resume(&r.session, None).await.unwrap();
    assert_eq!(until(&r, |g| g.state != GoalState::Active && !g.in_turn).await.state, GoalState::Done, "the work went on and ended by itself");
}

/// What only the owner may confirm, and what runs only where he is (a paid media job), is refused in a goal turn before any card,
/// in every mode: the turn is sent as a task's.
#[tokio::test]
async fn a_goal_turn_runs_no_call_that_needs_the_owner_there() {
    for (mode, tool) in [(PermissionMode::Full, "owner_only"), (PermissionMode::Ask, "owner_only"), (PermissionMode::Full, "paid_job"), (PermissionMode::Ask, "paid_job")] {
        let r = rig_in(mode, vec![Step::Call(tool, json!({})), Step::Call("goal_end", json!({"outcome": "blocked", "reason": "needs the owner"}))]).await;
        r.goals.set(&r.session, "Do what only the owner may", None).await.unwrap();
        until(&r, state(GoalState::Blocked)).await;
        assert_eq!(r.ran.load(Ordering::SeqCst), 0, "{mode:?} {tool}");
        let results: Vec<String> = r.agent.messages(&r.session).await.unwrap().into_iter().filter(|m| m.role == Role::Tool).map(|m| m.content).collect();
        assert!(results[0].starts_with("not executed:") && results[0].contains("a task or schedule"), "{mode:?} {tool} {results:?}");
        assert!(r.agent.broker().pending().is_empty(), "no card was raised");
    }
}

/// Every request costs more than the line at which the owner is asked.
struct Dear;

impl kagent_core::agent::spend::Spend for Dear {
    fn caps(&self) -> kagent_core::agent::spend::rules::Caps {
        kagent_core::agent::spend::rules::Caps { currency: "USD".into(), ask_per_request: Some(1), per_conversation_per_day: None, per_day: None }
    }
    fn price(&self, _: &str) -> kagent_core::agent::spend::Priced {
        kagent_core::agent::spend::Priced::Input(1_000_000_000)
    }
    fn spent(&self, _: &str) -> kagent_core::agent::spend::rules::Spent {
        Default::default()
    }
    fn answered(&self, _: &str, _: &str, _: &kagent_core::protocol::Usage) -> kagent_core::agent::spend::Charge {
        kagent_core::agent::spend::Charge { micro: Some(7), currency: "USD".into(), estimated: true }
    }
}

/// At the line where the owner would be asked about the cost, a goal turn ends: no card, no request to the model, and the goal is paused.
#[tokio::test]
async fn at_a_spend_line_a_goal_turn_ends_without_a_card_and_the_goal_is_paused() {
    let r = rig(vec![]).await;
    r.agent.set_spend(Arc::new(Dear));
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    let goal = until(&r, state(GoalState::Paused)).await;
    assert_eq!(goal.reason.as_deref(), Some(FAILED));
    assert_eq!(r.model.1.load(Ordering::SeqCst), 0, "nothing was sent to the model");
    assert!(r.agent.broker().pending().is_empty(), "no card was raised");
    let said: Vec<String> = r.agent.messages(&r.session).await.unwrap().into_iter().map(|m| m.content).collect();
    assert!(said.iter().any(|m| m.contains("nobody can answer here")), "{said:?}");
}

/// A Pause that came after the turn was counted and before it ran cancelled nothing: the driver reads the goal again once the turn
/// has started and cancels it.
#[tokio::test]
async fn a_goal_turn_that_started_for_a_goal_paused_meanwhile_is_cancelled() {
    let r = rig(vec![Step::Hold]).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    held(&r).await;
    let acts = r.goals.acts_on(&r.session);
    r.goals.cancel_unwanted(&r.session, acts).await;
    assert!(r.agent.is_running(&r.session).await, "a turn of the active goal runs on");
    // As such a Pause leaves it: the goal paused, the turn not cancelled.
    r.agent.change_goal(&r.session, |at| at.as_mut().is_some_and(|g| { g.end(GoalState::Paused, BY_OWNER, chrono::Utc::now()); true })).await.unwrap();
    r.goals.cancel_unwanted(&r.session, acts).await;
    tokio::time::timeout(std::time::Duration::from_secs(10), r.agent.wait_idle(&r.session)).await.expect("the turn was cancelled");
    assert_eq!(until(&r, |g| !g.in_turn).await.reason.as_deref(), Some(BY_OWNER));
}

/// The driver denies the cards of work nobody attends, not a card of the owner's own turn or of a child he started.
#[tokio::test]
async fn a_card_of_work_the_owner_attends_is_not_denied_by_the_driver() {
    let r = rig(vec![Step::Call("danger", json!({}))]).await;
    r.agent.send_with(&r.session, "do it for me".into(), Via::Text, kagent_core::agent::TurnOpts { by_owner: true, ..Default::default() }).await.unwrap();
    for _ in 0..2000 {
        if !r.agent.broker().pending().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(r.agent.broker().pending().len(), 1);
    r.goals.deny_waiting(&r.session);
    assert_eq!(r.agent.broker().pending().len(), 1, "his card waits for him");
    r.agent.permissions().set_unattended(&r.session, true);
    r.goals.deny_waiting(&r.session);
    assert!(r.agent.broker().pending().is_empty(), "the card of a turn nobody attends is denied");
    r.agent.permissions().set_unattended(&r.session, false);
    r.agent.wait_idle(&r.session).await;
    assert_eq!(r.ran.load(Ordering::SeqCst), 0);
}

/// A root action in a goal turn is refused before any card (section 6.3): no card goes up for the driver to deny.
#[tokio::test]
async fn a_root_action_in_a_goal_turn_raises_no_card() {
    let r = rig_in(PermissionMode::Full, vec![Step::Call("as_root", json!({})), Step::Call("goal_end", json!({"outcome": "blocked", "reason": "needs the owner"}))]).await;
    r.goals.set(&r.session, "Update the system", None).await.unwrap();
    until(&r, state(GoalState::Blocked)).await;
    assert_eq!(r.ran.load(Ordering::SeqCst), 0);
    let results: Vec<String> = r.agent.messages(&r.session).await.unwrap().into_iter().filter(|m| m.role == Role::Tool).map(|m| m.content).collect();
    assert!(results[0].starts_with("not executed:") && results[0].contains("a turn nobody attends"), "{results:?}");
    assert!(r.agent.broker().pending().is_empty());
}

/// The driver's loop cancels a turn that started for a goal the owner changed meanwhile: the call stands right after the start.
#[test]
fn the_driver_checks_the_goal_again_right_after_a_turn_started() {
    let code = include_str!("mod.rs");
    let started = code.split("Ok(Some((_, handle))) => {").nth(1).unwrap();
    assert!(started.trim_start().starts_with("self.cancel_unwanted(session, acts).await;"), "{}", &started[..120]);
}
