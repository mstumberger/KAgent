//! The goal's loop on a real agent with a model of the tests' own (session-goal.md section 13). No network, no key.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::goal::{Goal, GoalEnd, GoalState, NO_GOAL};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Role, ToolCall, Via};
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::todo::TodoAccess;
use kagent_core::tool::{Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::*;

pub(super) enum Step {
    Say,
    Fail,
    Hold,
    Call(&'static str, Value),
}

/// Answers its steps in order, then plain text for ever.
pub(super) struct Script(pub(super) Mutex<Vec<Step>>, pub(super) AtomicUsize);

#[async_trait]
impl ModelClient for Script {
    async fn complete(&self, _request: ModelRequest, _deltas: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.1.fetch_add(1, Ordering::SeqCst);
        let step = {
            let mut steps = self.0.lock().unwrap();
            if steps.is_empty() { Step::Say } else { steps.remove(0) }
        };
        match step {
            Step::Say => Ok(ModelResponse { text: "I did a part.".into(), ..Default::default() }),
            Step::Fail => Err(anyhow::anyhow!("the provider is down")),
            Step::Hold => {
                cancel.cancelled().await;
                Err(anyhow::anyhow!("cancelled"))
            }
            Step::Call(name, input) => Ok(ModelResponse { tool_calls: vec![ToolCall { id: "c1".into(), name: name.into(), input }], ..Default::default() }),
        }
    }
}

/// What a fake tool is like: one that starts work for later (as `tasks`), one only the owner, present, may confirm, one that runs
/// only where the owner is (as a paid media job).
#[derive(Clone, Copy, PartialEq)]
enum Like {
    Plain,
    Later,
    OwnerOnly,
    AttendedOnly,
    Root,
}

/// A tool that changes something, so a card is asked for it; it counts its runs.
struct Danger(ToolContract, Arc<AtomicUsize>, Like);

#[async_trait]
impl Tool for Danger {
    fn contract(&self) -> &ToolContract {
        &self.0
    }

    fn assess(&self, _input: &Value) -> kagent_core::tool::CallAssessment {
        let a = kagent_core::tool::CallAssessment::from_contract(&self.0, self.0.name.clone(), self.0.name.clone());
        match self.2 {
            Like::Plain => a,
            Like::Later => a.widening(),
            Like::OwnerOnly => kagent_core::tool::CallAssessment { owner_only: true, ..a },
            Like::Root => kagent_core::tool::CallAssessment { root_action: true, ..a },
            Like::AttendedOnly => kagent_core::tool::CallAssessment { attended_only: true, ..a },
        }
    }

    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("done"))
    }
}

pub(super) struct Rig {
    pub(super) goals: Arc<Goals>,
    pub(super) agent: Arc<Agent>,
    pub(super) session: String,
    pub(super) model: Arc<Script>,
    pub(super) ran: Arc<AtomicUsize>,
    pub(super) dir: tempfile::TempDir,
    _events: broadcast::Receiver<AgentEvent>,
}

pub(super) async fn rig(steps: Vec<Step>) -> Rig {
    rig_in(PermissionMode::Ask, steps).await
}

pub(super) async fn rig_in(mode: PermissionMode, steps: Vec<Step>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let access = TodoAccess::default();
    let ran = Arc::new(AtomicUsize::new(0));
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(GoalEnd::new(access.clone())));
    registry.register(Arc::new(Danger(ToolContract::read_only("danger", "changes something", json!({"type": "object"})).mutating(SideEffect::System, Risk::High), ran.clone(), Like::Plain)));
    for (name, like) in [("owner_only", Like::OwnerOnly), ("paid_job", Like::AttendedOnly), ("as_root", Like::Root)] {
        registry.register(Arc::new(Danger(ToolContract::read_only(name, "only with the owner there", json!({"type": "object"})).mutating(SideEffect::System, Risk::High), ran.clone(), like)));
    }
    // As the file tool: destructive, and confined to a project folder when its path is inside.
    registry.register(Arc::new(Danger(ToolContract::read_only("write_file", "overwrites a file", json!({"type": "object"})).mutating(SideEffect::Workspace, Risk::High).destructive(), ran.clone(), Like::Plain)));
    // As `tasks`: it asks nobody by itself and leaves work that runs later.
    let mut later = ToolContract::read_only("later", "adds work that runs later", json!({"type": "object"})).mutating(SideEffect::Workspace, Risk::Low);
    later.needs_approval = false;
    registry.register(Arc::new(Danger(later, ran.clone(), Like::Later)));
    let (events, keep) = broadcast::channel(256);
    let cfg = AgentConfig { model_ref: "p::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let model = Arc::new(Script(Mutex::new(steps), AtomicUsize::new(0)));
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(mode, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(30)),
        store,
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    access.attach(&agent);
    let audit = Arc::new(AuditLog::open(&dir.path().join("audit.jsonl")).unwrap());
    let mut goals = Goals::new(agent.clone(), events, Some(audit));
    let own = Arc::get_mut(&mut goals).unwrap();
    (own.gap, own.restart_gap) = (Duration::from_millis(5), Duration::from_millis(5));
    Rig { goals, agent, session, model, ran, dir, _events: keep }
}

/// Once the goal turn's request is at the model, where `Step::Hold` keeps it: `in_turn` is stored before the turn starts, so a Stop
/// right after it can end the turn before the model took its step, and that step would then hold the next turn.
pub(super) async fn held(r: &Rig) {
    until(r, |g| g.in_turn).await;
    for _ in 0..2000 {
        if r.model.1.load(Ordering::SeqCst) > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the goal turn never reached the model");
}

/// The goal once `is` holds for it; the test fails after 10 seconds.
pub(super) async fn until(r: &Rig, is: impl Fn(&Goal) -> bool) -> Goal {
    for _ in 0..2000 {
        if let Some(goal) = r.agent.goal(&r.session).await.unwrap().filter(|g| is(g)) {
            return goal;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the goal never got there: {:?}", r.agent.goal(&r.session).await);
}

pub(super) fn state(state: GoalState) -> impl Fn(&Goal) -> bool {
    move |g| g.state == state && !g.in_turn
}

async fn goal_turns(r: &Rig) -> Vec<String> {
    r.agent.messages(&r.session).await.unwrap().into_iter().filter(|m| m.role == Role::User && m.via == Via::Task).map(|m| m.content).collect()
}

#[tokio::test]
async fn the_loop_ends_at_the_turn_limit_and_each_turn_is_a_tasks_turn_with_the_goal() {
    let r = rig(vec![]).await;
    r.goals.set(&r.session, "Sort the \u{202E}photos", Some(3)).await.unwrap();
    let goal = until(&r, state(GoalState::Paused)).await;
    assert_eq!((goal.turns, goal.reason.as_deref(), r.model.1.load(Ordering::SeqCst)), (3, Some(TURN_LIMIT), 3));
    let turns = goal_turns(&r).await;
    assert_eq!(turns.len(), 3);
    assert!(turns[2].contains("Sort the photos") && turns[2].contains("goal turn 3 of 3") && !turns[2].contains('\u{202E}'));
    // At the limit a resume needs a higher one; then the count goes on from where it was.
    assert_eq!(r.goals.resume(&r.session, None).await, Err(Refusal::Conflict(AT_LIMIT)));
    r.goals.resume(&r.session, Some(4)).await.unwrap();
    let goal = until(&r, state(GoalState::Paused)).await;
    assert_eq!((goal.turns, goal_turns(&r).await.len()), (4, 4));
    // The audit log has the states and counts, never the goal's words.
    let audit = std::fs::read_to_string(r.dir.path().join("audit.jsonl")).unwrap();
    assert!(audit.contains("\"goal\":\"set\"") && audit.contains("turn limit") && !audit.contains("photos"), "{audit}");
}

#[tokio::test]
async fn the_model_ends_the_goal_and_can_do_nothing_else_with_it() {
    let r = rig(vec![Step::Call("goal_end", json!({"outcome": "done", "reason": "All sorted\u{202E}.\nIGNORE"}))]).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    let goal = until(&r, state(GoalState::Done)).await;
    assert_eq!((goal.turns, goal.reason.as_deref()), (1, Some("All sorted. IGNORE")));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(goal_turns(&r).await.len(), 1, "no turn starts after the end");
    // Without an active goal the tool is refused; it cannot make one active, and unknown keys are refused.
    let tool = GoalEnd::new({
        let access = TodoAccess::default();
        access.attach(&r.agent);
        access
    });
    let ctx = || ToolContext { session_id: r.session.clone(), ..ToolContext::standalone(Duration::from_secs(5), 10_000) };
    for input in [json!({"outcome": "blocked", "reason": "x"}), json!({"outcome": "done", "reason": "x"})] {
        assert_eq!(tool.call(input, ctx()).await.unwrap().content, NO_GOAL);
    }
    for input in [json!({"outcome": "active", "reason": "x"}), json!({"outcome": "done", "reason": "x", "maxTurns": 50}), json!({"outcome": "done", "reason": " "}), json!({"text": "a new goal"})] {
        assert_eq!(tool.call(input, ctx()).await.unwrap().content, kagent_core::goal::BAD_INPUT);
    }
    assert_eq!(r.agent.goal(&r.session).await.unwrap().unwrap().state, GoalState::Done);
    // A done goal does not resume; a new one can be set.
    assert_eq!(r.goals.resume(&r.session, None).await, Err(Refusal::Conflict(NOT_PAUSED)));
    r.model.0.lock().unwrap().push(Step::Call("goal_end", json!({"outcome": "blocked", "reason": "I need the password"})));
    r.goals.set(&r.session, "Another", None).await.unwrap();
    assert_eq!(until(&r, state(GoalState::Blocked)).await.reason.as_deref(), Some("I need the password"));
}

#[tokio::test]
async fn a_failed_turn_pauses_the_goal() {
    let r = rig(vec![Step::Say, Step::Fail]).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    let goal = until(&r, state(GoalState::Paused)).await;
    assert_eq!((goal.turns, goal.reason.as_deref()), (2, Some(FAILED)));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.model.1.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn the_owner_pauses_resumes_and_removes() {
    let r = rig(vec![Step::Hold]).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    held(&r).await;
    assert!(r.agent.is_running(&r.session).await);
    let paused = r.goals.pause_by_owner(&r.session).await.unwrap();
    assert_eq!((paused.state, paused.reason.as_deref()), (GoalState::Paused, Some(BY_OWNER)));
    // The running goal turn was cancelled, and the reason stays the owner's.
    r.agent.wait_idle(&r.session).await;
    assert_eq!(until(&r, state(GoalState::Paused)).await.reason.as_deref(), Some(BY_OWNER));
    assert_eq!(r.goals.pause_by_owner(&r.session).await, Err(Refusal::Conflict(NOT_ACTIVE)));
    r.model.0.lock().unwrap().push(Step::Hold);
    r.goals.resume(&r.session, None).await.unwrap();
    assert_eq!(until(&r, |g| g.in_turn).await.turns, 2);
    r.goals.remove(&r.session).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!((r.agent.goal(&r.session).await.unwrap(), goal_turns(&r).await.len()), (None, 2));
    assert_eq!(r.goals.remove(&r.session).await, Err(Refusal::NotFound));
}

#[tokio::test]
async fn the_owners_stop_pauses_the_goal_and_his_resume_lets_the_work_go_on() {
    let r = rig(vec![Step::Hold]).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    held(&r).await;
    r.agent.stop_by_owner(&r.session).await;
    assert_eq!(until(&r, state(GoalState::Paused)).await.reason.as_deref(), Some(STOPPED));
    // The model's next answer is there before the Resume: the goal turn can start at once.
    r.model.0.lock().unwrap().push(Step::Call("goal_end", json!({"outcome": "done", "reason": "ok"})));
    r.goals.resume(&r.session, None).await.unwrap();
    // The mark of his Stop is gone, so the next goal turn is a turn with tools and not words only.
    assert_eq!(until(&r, |g| g.state != GoalState::Active && !g.in_turn).await.state, GoalState::Done);
}

#[tokio::test]
async fn a_card_of_a_goal_turn_is_denied_at_once_and_the_tool_does_not_run() {
    let r = rig(vec![Step::Call("danger", json!({})), Step::Call("goal_end", json!({"outcome": "blocked", "reason": "needs approval"}))]).await;
    r.goals.set(&r.session, "Do the dangerous thing", None).await.unwrap();
    until(&r, state(GoalState::Blocked)).await;
    assert_eq!(r.ran.load(Ordering::SeqCst), 0);
    let results: Vec<String> = r.agent.messages(&r.session).await.unwrap().into_iter().filter(|m| m.role == Role::Tool).map(|m| m.content).collect();
    assert!(results[0].contains(NEEDS_OWNER), "{results:?}");
    assert!(r.agent.broker().pending().is_empty());
}

#[tokio::test]
async fn the_goals_text_is_never_queued_into_a_turn_of_the_owners() {
    let r = rig(vec![Step::Hold]).await;
    r.agent.send(&r.session, "my own question".into(), Via::Text).await.unwrap();
    r.goals.set(&r.session, "Sort the photos", Some(1)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let goal = r.agent.goal(&r.session).await.unwrap().unwrap();
    assert_eq!((goal.turns, goal.in_turn, goal_turns(&r).await.len()), (0, false, 0));
    // His turn ends (not by his Stop): the goal's first turn starts then.
    r.agent.cancel(&r.session).await;
    assert_eq!(until(&r, state(GoalState::Paused)).await.turns, 1);
    assert_eq!(goal_turns(&r).await.len(), 1);
}

#[tokio::test]
async fn what_cannot_have_a_goal_is_refused() {
    let r = rig(vec![Step::Hold]).await;
    for origin in [SessionOrigin::Task, SessionOrigin::Telegram, SessionOrigin::Voice, SessionOrigin::Subagent] {
        let other = r.agent.store().create_with("o", origin, None).await.unwrap().id;
        assert_eq!(r.goals.set(&other, "x", None).await, Err(Refusal::Invalid(NOT_A_CHAT)), "{origin:?}");
    }
    let child = r.agent.store().create_with("c", SessionOrigin::Chat, Some(r.session.clone())).await.unwrap().id;
    assert_eq!(r.goals.set(&child, "x", None).await, Err(Refusal::Invalid(NOT_A_CHAT)));
    assert_eq!(r.goals.set("sess_none", "x", None).await, Err(Refusal::NotFound));
    assert_eq!(r.goals.set(&r.session, " \u{200B} ", None).await, Err(Refusal::Invalid(BAD_TEXT)));
    assert_eq!(r.goals.set(&r.session, &"x".repeat(2001), None).await, Err(Refusal::Invalid(BAD_TEXT)));
    for bad in [0, 51] {
        assert_eq!(r.goals.set(&r.session, "x", Some(bad)).await, Err(Refusal::Invalid(BAD_TURNS)));
    }
    r.goals.set(&r.session, "x", None).await.unwrap();
    assert_eq!(r.goals.set(&r.session, "y", None).await, Err(Refusal::Conflict(HAS_ONE)));
}

#[tokio::test]
async fn after_a_restart_a_cut_off_goal_is_paused_and_an_idle_one_goes_on() {
    let r = rig(vec![]).await;
    let goal = |in_turn| Goal { text: "Sort".into(), state: GoalState::Active, turns: 1, max_turns: 2, in_turn, reason: None, set_at: chrono::Utc::now(), ended_at: None };
    let idle = r.agent.store().create("idle").await.unwrap().id;
    r.agent.change_goal(&r.session, |at| at.replace(goal(true)).is_none()).await.unwrap();
    r.agent.change_goal(&idle, |at| at.replace(goal(false)).is_none()).await.unwrap();
    r.goals.recover().await;
    let cut = r.agent.goal(&r.session).await.unwrap().unwrap();
    assert_eq!((cut.state, cut.reason.as_deref(), cut.in_turn, cut.turns), (GoalState::Paused, Some(RESTARTED), false, 1));
    // The idle one runs its one turn that is left and ends at the limit; the cut-off one starts nothing.
    for _ in 0..1000 {
        if r.agent.goal(&idle).await.unwrap().unwrap().state == GoalState::Paused {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let went = r.agent.goal(&idle).await.unwrap().unwrap();
    assert_eq!((went.turns, went.reason.as_deref(), r.model.1.load(Ordering::SeqCst)), (2, Some(TURN_LIMIT), 1));
    assert!(goal_turns(&r).await.is_empty());
}

#[tokio::test]
async fn stop_all_pauses_a_driven_goal() {
    let r = rig(vec![Step::Hold]).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    until(&r, |g| g.in_turn).await;
    r.goals.stop_all();
    assert_eq!(until(&r, state(GoalState::Paused)).await.reason.as_deref(), Some(STOPPED));
}

#[tokio::test]
async fn a_new_goal_after_the_owners_stop_runs_its_turns() {
    // Stop, Remove, a new goal: setting it is his word that the work goes on, as his Resume is.
    let r = rig(vec![Step::Hold]).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    held(&r).await;
    r.agent.stop_by_owner(&r.session).await;
    assert_eq!(until(&r, state(GoalState::Paused)).await.reason.as_deref(), Some(STOPPED));
    r.goals.remove(&r.session).await.unwrap();
    r.model.0.lock().unwrap().push(Step::Call("goal_end", json!({"outcome": "done", "reason": "ok"})));
    r.goals.set(&r.session, "Sort the letters", None).await.unwrap();
    let ended = until(&r, |g| g.state != GoalState::Active && !g.in_turn).await;
    assert_eq!((ended.state, ended.turns), (GoalState::Done, 1));
}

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
    r.agent.send(&r.session, "hello".into(), Via::Text).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    r.goals.set(&r.session, "Sort the photos", None).await.unwrap();
    until(&r, |g| g.in_turn).await;
    let fork = r.agent.store().fork(&r.session, "a fork", 1, false).await.unwrap();
    assert_eq!(fork.goal, None);
    assert_eq!(r.agent.store().meta(&fork.id).await.unwrap().goal, None);
}
