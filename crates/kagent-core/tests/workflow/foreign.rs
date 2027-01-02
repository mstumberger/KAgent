//! Another project's runs follow its rule (routes.md section 12.11): a run belongs to its project folder. `workflow_status`, `workflow_stop`
//! and `workflow_answer` answer for a run the turn may not receive exactly as for one that does not exist, the scorecard leaves its rows
//! out, a run is not started from a conversation the rule refuses, and the questions and notices of a run go to the conversation that
//! started it only when the rule allows its models. The decision is `ContentRules::may_receive`; the gate here is a fake of the daemon's.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::content_rule::{ContentGate, ContentRules, TurnScope};
use kagent_core::tool::{Tool, ToolContext};
use kagent_core::tools::workflow::{WorkflowAnswer, WorkflowRun, WorkflowStatus, WorkflowStop};
use kagent_core::workflow::scorecard::Scorecard;
use kagent_core::workflow::model::QuestionState;
use kagent_core::workflow::{EngineConfig, RunState, TaskState};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::rig::*;

const LOCAL: &str = "local::m";
const REMOTE: &str = "remote::m";
const TITLE: &str = "zebrahollow";

/// The ruled project allows the model `local::m` only; everything else has no rule.
pub struct Gate(pub String);
impl ContentGate for Gate {
    fn allows(&self, project: &str, scope: &TurnScope) -> bool {
        project != self.0 || (!scope.refs.is_empty() && scope.refs.iter().all(|r| r == LOCAL))
    }
    fn restricts(&self, project: &str) -> bool {
        project == self.0
    }
}

fn scope(project: Option<&str>, refs: &[&str]) -> TurnScope {
    TurnScope { project: project.map(String::from), refs: refs.iter().map(|r| r.to_string()).collect() }
}

/// A rig whose project is the ruled one.
async fn ruled() -> (Wf, Arc<ContentRules>) {
    let w = wf().await;
    let rules = Arc::new(ContentRules::default());
    rules.set_gate(Arc::new(Gate(w.project.to_string_lossy().to_string())));
    w.engine.set_content_rules(rules.clone());
    (w, rules)
}

async fn call(tool: &dyn Tool, session: &str, input: Value) -> (bool, String) {
    let mut ctx = ToolContext::standalone(Duration::from_secs(5), 200_000);
    ctx.session_id = session.into();
    let out = tool.call(input, ctx).await.unwrap();
    (out.is_error, out.content)
}

/// A run of the ruled project with a distinctive title, planned by the scripted planner and waiting for the owner's approval.
async fn planned(w: &Wf, origin: Option<&str>) -> String {
    w.model.script("Plan: zebrahollow", vec![plan(&[("T1", &[], &[])])]);
    let id = w.start_with("plan-implement-review", TITLE, origin).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    id
}

#[tokio::test]
async fn a_turn_the_rule_refuses_is_told_of_no_run_of_the_project() {
    let (w, rules) = ruled().await;
    let id = planned(&w, None).await;
    let (status, stop, answer) = (WorkflowStatus::new(w.waccess.clone()), WorkflowStop::new(w.waccess.clone()), WorkflowAnswer::new(w.waccess.clone()));
    let ask = |run: &str| json!({"run": run, "question": "q_000000", "text": "x"});
    rules.set_scope("remote", scope(Some("/elsewhere"), &[REMOTE]));
    // By id: the words are those of an id that does not exist, with the id of the call.
    for (tool, make) in [(&status as &dyn Tool, (|r: &str| json!({"run": r})) as fn(&str) -> Value), (&stop, |r| json!({"run": r}))] {
        let real = call(tool, "remote", make(&id)).await;
        let none = call(tool, "remote", make("run_00000000")).await;
        assert_eq!(real.1.replace(&id, "ID"), none.1.replace("run_00000000", "ID"), "the same branch");
        assert!(!real.1.contains(TITLE), "{}", real.1);
    }
    let real = call(&answer, "remote", ask(&id)).await;
    assert_eq!(real.1.replace(&id, "ID"), call(&answer, "remote", ask("run_00000000")).await.1.replace("run_00000000", "ID"));
    // Not listed, with or without a project of the conversation.
    let (_, list) = call(&status, "remote", json!({})).await;
    assert!(!list.contains(TITLE) && !list.contains(&id), "{list}");
    // Nothing was stopped.
    assert_eq!(w.run(&id).state, RunState::AwaitingApproval);
    // Rules that cannot be read (no gate) and a session with no recorded turn withhold; a turn the rule allows, and the project's own, see it.
    let (_, none) = call(&status, "no-turn", json!({"run": id})).await;
    assert!(!none.contains(TITLE), "{none}");
    rules.set_scope("local", scope(Some("/elsewhere"), &[LOCAL]));
    let (_, shown) = call(&status, "local", json!({"run": id})).await;
    assert!(shown.contains(TITLE) && shown.contains(&id), "{shown}");
    rules.set_scope("own", scope(Some(&w.project.to_string_lossy()), &[REMOTE]));
    let (_, own) = call(&status, "own", json!({})).await;
    assert!(own.contains(&id), "its own project: {own}");
}

#[tokio::test]
async fn a_gate_that_is_not_installed_withholds() {
    let w = wf().await;
    let rules = Arc::new(ContentRules::default());
    w.engine.set_content_rules(rules.clone());
    let id = planned(&w, None).await;
    rules.set_scope("s", scope(None, &[LOCAL]));
    let (_, said) = call(&WorkflowStatus::new(w.waccess.clone()), "s", json!({"run": id})).await;
    assert!(!said.contains(TITLE), "fail closed: {said}");
}

#[tokio::test]
async fn the_scorecard_leaves_out_the_rows_of_a_run_the_turn_may_not_receive() {
    let (w, rules) = ruled().await;
    let sc = Arc::new(Scorecard::new(w.dir.path().join("data/scorecard.jsonl")));
    w.engine.set_scorecard(sc.clone());
    w.model.script("Implement T1: Title T1", vec![say("changed a.rs")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = planned(&w, None).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_state(&id, RunState::Done).await;
    assert!(!sc.snapshot().0.is_empty());
    let status = WorkflowStatus::new(w.waccess.clone());
    rules.set_scope("remote", scope(None, &[REMOTE]));
    rules.set_scope("local", scope(None, &[LOCAL]));
    let (_, withheld) = call(&status, "remote", json!({"scorecard": true})).await;
    let (_, shown) = call(&status, "local", json!({"scorecard": true})).await;
    assert!(shown.contains("implementer"), "{shown}");
    assert!(!withheld.contains("implementer") && !withheld.contains("reviewer"), "{withheld}");
}

#[tokio::test]
async fn a_run_is_not_started_from_a_conversation_the_rule_refuses() {
    let (w, rules) = ruled().await;
    let tool = WorkflowRun::new(w.waccess.clone());
    let project = w.project.to_string_lossy().to_string();
    let input = json!({"workflow": "plan-only", "goal": "write the zebra plan", "project": project});
    rules.set_scope("remote", scope(Some("/elsewhere"), &[REMOTE]));
    let (_, said) = call(&tool, "remote", input.clone()).await;
    assert!(said.contains("rule does not allow"), "{said}");
    assert!(w.engine.list(None).is_empty(), "nothing started");
    w.model.script("Plan: write the zebra plan", vec![plan(&[("T1", &[], &[])])]);
    rules.set_scope("local", scope(Some("/elsewhere"), &[LOCAL]));
    let (_, ok) = call(&tool, "local", input).await;
    assert!(ok.contains("Started run"), "{ok}");
}

/// The conversation that started a run, in the folder `project`, with the scope of its last turn.
async fn origin(w: &Wf, rules: &ContentRules, project: &str, refs: &[&str]) -> String {
    let id = w.store.create("chat").await.unwrap().id;
    w.agent.set_project(&id, Some(project.to_string())).await.unwrap();
    rules.set_scope(&id, scope(Some(project), refs));
    id
}

async fn told(w: &Wf, chat: &str) -> String {
    tokio::time::sleep(Duration::from_millis(400)).await;
    w.store.load_messages(chat).await.unwrap().into_iter().map(|m| m.content).collect::<Vec<_>>().join("\n")
}

#[tokio::test]
async fn the_questions_and_notices_of_a_run_go_to_the_conversation_that_started_it_only_when_the_rule_allows() {
    let (w, rules) = ruled().await;
    w.engine.set_config(EngineConfig { answer_wait: Duration::from_secs(60), ..Default::default() });
    let (refused, allowed) = (origin(&w, &rules, "/elsewhere", &[REMOTE]).await, origin(&w, &rules, "/elsewhere-2", &[LOCAL]).await);
    for (chat, hears) in [(&refused, false), (&allowed, true)] {
        w.model.script("Plan: zebrahollow", vec![plan(&[("T1", &[], &[])])]);
        w.model.script("Implement T1: Title T1", vec![Step::Hold]);
        let id = w.start_with("plan-implement-review", TITLE, Some(chat)).await.id;
        w.until_state(&id, RunState::AwaitingApproval).await;
        let notice = told(&w, chat).await;
        assert_eq!(notice.contains("needs the owner"), hears, "the plan's notice to {chat}: {notice}");
        assert_eq!(notice.contains(TITLE), hears, "{notice}");
        w.engine.approve_plan(&id, None).unwrap();
        w.until_task(&id, "T1", TaskState::Implementing).await;
        until(10, "the implementer's record", || !w.run(&id).tasks[0].workers.is_empty()).await;
        let session = w.session_of(&id, "T1", "implementer");
        let (engine, s) = (w.engine.clone(), session);
        let asked = tokio::spawn(async move { engine.ask(&s, "Which database?", vec![], false, &CancellationToken::new()).await });
        until(10, "the question", || !w.run(&id).questions.is_empty()).await;
        let state = w.run(&id).questions[0].state;
        assert_eq!(state, if hears { QuestionState::Open } else { QuestionState::Escalated }, "the question for {chat}");
        let text = told(&w, chat).await;
        assert_eq!(text.contains("Which database?"), hears, "{text}");
        let _ = asked.await;
        w.engine.stop_run(&id).await.unwrap();
    }
}

#[tokio::test]
async fn the_conversation_of_the_project_itself_is_told_without_a_recorded_turn() {
    let (w, _rules) = ruled().await;
    let chat = w.store.create("chat").await.unwrap().id;
    w.agent.set_project(&chat, Some(w.project.to_string_lossy().to_string())).await.unwrap();
    planned(&w, Some(&chat)).await;
    assert!(told(&w, &chat).await.contains(TITLE), "it started the run from inside the project");
}
