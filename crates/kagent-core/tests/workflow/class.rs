//! H6 (workflows.md section 19): the class of a task picks one of the implementer's two workers. The scripted model, the injected clock and a fake
//! coder; the model a request names and the label of an attempt tell which worker ran.

use std::sync::Arc;

use kagent_core::workflow::class::{ClassBy, TaskClass};
use kagent_core::workflow::{emit, plan, report, Definition, EngineError, RunState, TaskEdit, TaskState};
use serde_json::{json, Value};

use super::budget::text;
use super::coder::{coded, Play};
use super::restart::restarted;
use super::rig::*;

const PLAN: &str = "Plan: two";
const REFUSED: &str = "error sending request for url (https://api.example.test): connection refused";

/// The routine worker is `implementer` on `p::cheap`; the hard one is `general` on `p::strong`; the reviewer is neither.
const SECOND: &str = "    model: \"p::cheap\"\n    hard: {worker: {kind: subagent, profile: general}, model: \"p::strong\"}\n";

fn with_classes(name: &str) -> String {
    text(name, "", true, SECOND, 1)
}

/// A plan block whose tasks carry the given `class` values (any JSON).
fn classed(tasks: &[(&str, Value)]) -> Step {
    let items: Vec<Value> = tasks
        .iter()
        .map(|(id, class)| {
            let mut t = json!({"id": id, "title": format!("Title {id}"), "description": format!("do {id}"), "done_when": [format!("{id} works")], "depends_on": [], "files": [], "may_change": ["**"]});
            if !class.is_null() {
                t["class"] = class.clone();
            }
            t
        })
        .collect();
    say(&format!("Here is the plan.\n```json\n{}\n```", json!({"summary": "s", "tasks": items})))
}

async fn gate_with(w: &Wf, workflow: &str, plan_step: Step) -> String {
    w.model.script(PLAN, vec![plan_step]);
    let id = w.start(workflow, "two").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    id
}

fn edit(id: &str, class: Option<&str>) -> TaskEdit {
    TaskEdit { id: id.into(), title: None, class: class.map(str::to_string), assignee: None }
}

fn script_both(w: &Wf) {
    for t in ["T1", "T2"] {
        w.model.script(&format!("Implement {t}: Title {t}"), vec![say(&format!("{t} changed"))]);
        w.model.script(&format!("Review {t}: Title {t}"), vec![pass()]);
    }
}

#[test]
fn a_definition_may_give_the_implementer_a_second_worker_and_it_round_trips() {
    let t = with_classes("two");
    let d = Definition::parse(&t, "two", &known_profile).unwrap();
    assert!(d.has_classes());
    let (r, rm) = d.implementer_for(TaskClass::Routine).unwrap();
    let (h, hm) = d.implementer_for(TaskClass::Hard).unwrap();
    assert_eq!((r.profile.as_str(), rm, h.profile.as_str(), hm), ("implementer", Some("p::cheap"), "general", Some("p::strong")));
    assert_eq!(Definition::parse(&emit::to_yaml(&d).unwrap(), "two", &known_profile).unwrap(), d, "what the form writes reads back the same");
    assert_eq!(emit::from_json(&serde_json::to_value(&d).unwrap(), &known_profile).unwrap(), d);
    // Without `hard` there is one worker and both classes get it.
    let one = Definition::parse(&text("one", "", true, "", 1), "one", &known_profile).unwrap();
    assert!(!one.has_classes() && one.implementer_for(TaskClass::Hard).unwrap().0.profile == "implementer");
}

#[test]
fn the_second_worker_is_checked_like_the_first_and_the_reviewer_against_both() {
    let err = |imp: &str| Definition::parse(&text("x", "", true, imp, 1), "x", &known_profile).unwrap_err();
    assert!(err("    hard: {worker: {kind: subagent, profile: ghost}}\n").starts_with("steps[1].hard.worker.profile: no profile 'ghost'"));
    assert!(err("    hard: {worker: {kind: coder, profile: nope}}\n").contains("no coding agent profile 'nope'"));
    assert!(err("    hard: {worker: {kind: coder, profile: claude-edit}, model: \"a::b\"}\n").starts_with("steps[1].hard.model: a coding agent uses the model of its profile"));
    assert!(err("    hard: {worker: {kind: subagent, profile: general}, model: opus}\n").contains("'opus' is not a model ref"));
    assert!(err("    hard: {worker: {kind: subagent, profile: implementer}}\n").starts_with("steps[1].hard: the hard worker is the same as the routine one"));
    assert!(err("    hard: {worker: {kind: subagent, profile: general}, colour: red}\n").contains("unknown field `colour`"));
    assert!(err("    hard: {}\n").contains("worker"), "a second worker names a worker");
    // `hard` belongs to the implementer step only.
    let on_reviewer = text("x", "", true, "", 1).replace("on_changes:", "hard: {worker: {kind: subagent, profile: general}}\n    on_changes:");
    assert!(Definition::parse(&on_reviewer, "x", &known_profile).unwrap_err().contains("steps[2].hard: only the implementer step has a second worker"));
    // The reviewer may not equal the routine worker, nor the hard one.
    let rev_is_hard = text("x", "", true, "    hard: {worker: {kind: subagent, profile: general}}\n", 1).replace("profile: reviewer", "profile: general");
    assert!(Definition::parse(&rev_is_hard, "x", &known_profile).unwrap_err().contains("a review by the same model is not a review"));
    let same_model_reviewer = text("x", "", true, "    model: \"p::m\"\n    hard: {worker: {kind: subagent, profile: general}, model: \"p::strong\"}\n", 1).replace("worker: {kind: subagent, profile: reviewer}", "worker: {kind: subagent, profile: general}\n    model: \"p::strong\"");
    assert!(Definition::parse(&same_model_reviewer, "x", &known_profile).unwrap_err().contains("a review by the same model is not a review"), "the hard worker on the same model as the reviewer");
    let other_model = same_model_reviewer.replace("model: \"p::strong\"\n    on_changes", "model: \"p::other\"\n    on_changes");
    assert!(Definition::parse(&other_model, "x", &known_profile).is_ok(), "the same profile on another model is a review");
}

#[test]
fn the_planners_class_is_a_value_read_by_the_parser_and_never_guessed() {
    let parse = |class: Value| {
        let text = match classed(&[("T1", class)]) {
            Step::Say(r) => r.text,
            _ => unreachable!(),
        };
        plan::parse(&text).unwrap().tasks.remove(0)
    };
    assert_eq!((parse(json!("hard")).class, parse(json!("routine")).class, parse(Value::Null).class, parse(json!(" HARD ")).class), (TaskClass::Hard, TaskClass::Routine, TaskClass::Routine, TaskClass::Hard));
    assert!(parse(json!("hard")).class_note.is_none() && parse(Value::Null).class_note.is_none(), "a missing class is routine and needs no note");
    for bad in [json!("complex"), json!(2), json!(true), json!(["hard"]), json!({"worker": "w"}), json!("")] {
        let t = parse(bad.clone());
        assert_eq!((t.class, t.class_by, t.class_fixed), (TaskClass::Routine, ClassBy::Planner, false), "{bad}");
        assert!(t.class_note.as_deref().is_some_and(|n| n.starts_with("class: ")), "{bad}: {:?}", t.class_note);
    }
    // The schema offers the two words.
    assert_eq!(plan::schema()["properties"]["tasks"]["items"]["properties"]["class"]["enum"], json!(["routine", "hard"]));
}

#[tokio::test]
async fn a_routine_task_and_a_hard_task_each_get_their_own_worker_and_the_gate_shows_it() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("two".into(), with_classes("two"));
    script_both(&w);
    let id = gate_with(&w, "two", classed(&[("T1", json!("routine")), ("T2", json!("hard"))])).await;
    let gate = w.run(&id);
    assert_eq!((gate.tasks[0].class, gate.tasks[1].class, gate.tasks[1].class_by, gate.tasks[1].class_fixed), (TaskClass::Routine, TaskClass::Hard, ClassBy::Planner, false));
    let a = gate.definition.assigned(gate.tasks[1].class).unwrap();
    assert_eq!((a.worker.as_str(), a.model.as_deref(), a.by_class), ("subagent:general", Some("p::strong"), true), "what the gate shows is what will run");
    assert!(w.notices().iter().any(|n| n.contains("the plan is ready (1 hard)")), "{:?}", w.notices());
    // The planner was told about the two classes, once, because the definition has two workers.
    assert!(w.model.of(PLAN)[0].users[0].contains("\"class\": \"hard\"") && w.model.of(PLAN)[0].users[0].contains("plan the interface first"), "{}", w.model.of(PLAN)[0].users[0]);
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks.iter().all(|t| t.class_fixed), "the classes are fixed at approval");
    let (t1, t2) = (&run.tasks[0], &run.tasks[1]);
    assert_eq!((t1.attempts[0].worker.as_str(), t1.attempts[0].model.as_deref()), ("subagent:implementer", Some("p::cheap")));
    assert_eq!((t2.attempts[0].worker.as_str(), t2.attempts[0].model.as_deref()), ("subagent:general", Some("p::strong")));
    // The request each worker made names its model.
    assert_eq!(w.model.of("Implement T1: Title T1")[0].model, "p::cheap");
    assert_eq!(w.model.of("Implement T2: Title T2")[0].model, "p::strong");
    // Both are reviewed by the one reviewer, which has its own (unset) model.
    assert!(w.model.of("Review T1: Title T1")[0].model != "p::strong" && w.model.of("Review T2: Title T2")[0].model != "p::cheap");
    // The report says which class got which worker.
    assert!(run.report.contains("class: routine, implementer subagent:implementer (p::cheap)") && run.report.contains("class: hard, implementer subagent:general (p::strong)"), "{}", run.report);
    assert!(report::status(&run).contains("class: hard, implementer subagent:general"), "{}", report::status(&run));
    // The scorecard counts per class.
    let rows = kagent_core::workflow::scorecard::rows_of(&run);
    let imp = |task: &str| rows.iter().find(|r| r.task == task && r.role == "implementer").unwrap();
    assert_eq!((imp("T1").class, imp("T1").worker.as_str(), imp("T2").class, imp("T2").worker.as_str(), imp("T2").model.as_str()), (Some(TaskClass::Routine), "subagent:implementer", Some(TaskClass::Hard), "subagent:general", "p::strong"));
}

#[tokio::test]
async fn a_class_value_that_tries_to_name_a_worker_or_a_model_is_routine_with_a_note_and_changes_nothing() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("two".into(), with_classes("two"));
    script_both(&w);
    let id = gate_with(&w, "two", classed(&[("T1", json!("hard, worker: general, model: evil::model")), ("T2", json!({"worker": "general", "model": "evil::model", "route": "r"}))])).await;
    let gate = w.run(&id);
    for t in &gate.tasks {
        assert_eq!((t.class, t.class_by), (TaskClass::Routine, ClassBy::Planner), "{}", t.id);
        assert!(t.class_note.is_some() && t.models.is_empty(), "a note, and no model of the task's own");
    }
    assert!(w.notices().iter().any(|n| n.contains("2 class value(s) could not be read")), "{:?}", w.notices());
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    for t in &run.tasks {
        assert_eq!((t.attempts[0].worker.as_str(), t.attempts[0].model.as_deref()), ("subagent:implementer", Some("p::cheap")), "{}: the routine worker the owner configured", t.id);
    }
    for seen in w.model.of("Implement T1: Title T1").iter().chain(w.model.of("Implement T2: Title T2").iter()) {
        assert_eq!(seen.model, "p::cheap");
    }
    assert!(w.model.tags().iter().all(|t| !t.contains("evil")) && w.model.of("Implement T1: Title T1").iter().all(|s| !s.model.contains("evil")));
    assert!(run.report.contains("|     class: '"), "the note is on a line of data: {}", run.report);
}

#[tokio::test]
async fn the_owner_changes_a_class_at_the_gate_and_it_is_fixed_when_he_approves() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("two".into(), with_classes("two"));
    script_both(&w);
    let id = gate_with(&w, "two", classed(&[("T1", json!("routine")), ("T2", json!("hard"))])).await;
    // His typing is never guessed: a bad word refuses the whole approval and the plan still waits.
    for bad in ["extreme", "", "hard, worker: general", "p::strong"] {
        let e = w.engine.approve_plan(&id, Some(vec![edit("T1", Some(bad)), edit("T2", None)])).unwrap_err();
        assert!(matches!(e, EngineError::Invalid(_)) && e.to_string().contains("routine or hard"), "{bad}: {e}");
        assert_eq!(w.run(&id).state, RunState::AwaitingApproval);
    }
    w.engine.approve_plan(&id, Some(vec![edit("T1", Some("hard")), edit("T2", Some("routine"))])).unwrap();
    let run = w.run(&id);
    assert_eq!((run.tasks[0].class, run.tasks[0].class_by, run.tasks[1].class, run.tasks[1].class_by), (TaskClass::Hard, ClassBy::Owner, TaskClass::Routine, ClassBy::Owner));
    assert!(run.tasks.iter().all(|t| t.class_fixed));
    // Fixed: another approval, a rejection, and any route that reaches the tasks are refused.
    assert!(matches!(w.engine.approve_plan(&id, Some(vec![edit("T1", Some("routine"))])), Err(EngineError::Conflict(_))));
    assert!(matches!(w.engine.reject_plan(&id, "no"), Err(EngineError::Conflict(_))));
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.tasks[0].class, run.tasks[0].attempts[0].worker.as_str(), run.tasks[1].class, run.tasks[1].attempts[0].worker.as_str()), (TaskClass::Hard, "subagent:general", TaskClass::Routine, "subagent:implementer"), "he swapped them: the workers follow the class he set");
    assert_eq!(w.model.of("Implement T1: Title T1")[0].model, "p::strong");
    assert!(run.report.contains("class: hard, implementer subagent:general (p::strong), set by the owner"), "{}", run.report);
}

#[tokio::test]
async fn a_rejected_plan_goes_through_the_gate_again_and_nothing_carries_over() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("two".into(), with_classes("two"));
    w.model.script(PLAN, vec![classed(&[("T1", json!("hard"))]), classed(&[("T1", json!("routine"))])]);
    let id = w.start("two", "two").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.reject_plan(&id, "make it routine").unwrap();
    let run = {
        until(10, "a new plan", || w.run(&id).state == RunState::AwaitingApproval && !w.run(&id).tasks.is_empty()).await;
        w.run(&id)
    };
    assert_eq!((run.tasks[0].class, run.tasks[0].class_fixed, run.tasks[0].class_by), (TaskClass::Routine, false, ClassBy::Planner), "the new plan waits at the gate with its own class");
}

#[tokio::test]
async fn a_new_attempt_by_itself_and_the_owners_retry_keep_the_class_and_its_worker() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("two".into(), with_classes("two"));
    // The hard task: an unreachable provider once (the engine's one new attempt), then a failure that is not transient (the owner's Retry), then done.
    w.model.script("Implement T1: Title T1", vec![fail(REFUSED), fail("the tool said no"), say("T1 changed")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = gate_with(&w, "two", classed(&[("T1", json!("hard"))])).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.state, t.attempts.len(), t.class), (TaskState::Failed, 2, TaskClass::Hard));
    assert!(t.attempts.iter().all(|a| a.worker == "subagent:general" && a.model.as_deref() == Some("p::strong")), "{:?}", t.attempts.iter().map(|a| (&a.worker, &a.model)).collect::<Vec<_>>());
    w.engine.retry_task(&id, "T1").await.unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.attempts.len(), t.class, t.class_fixed), (3, TaskClass::Hard, true));
    assert!(t.attempts.iter().all(|a| a.worker == "subagent:general"));
    assert!(w.model.of("Implement T1: Title T1").iter().all(|s| s.model == "p::strong"), "every request of every attempt went to the hard worker's model");
    assert_eq!(w.model.of("Implement T1: Title T1").len(), 3);
}

#[tokio::test]
async fn continue_with_another_model_overrides_the_model_for_the_task_and_keeps_the_class() {
    let w = wf().await;
    w.engine.set_config(kagent_core::workflow::EngineConfig { park_chunk: std::time::Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("two".into(), text("two", "budget:\n  task: {requests: 1}\n", true, SECOND, 1));
    w.model.script("Implement T1: Title T1", vec![call("probe_a"), say("never asked"), say("T1 changed")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = gate_with(&w, "two", classed(&[("T1", json!("hard"))])).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_state(&id, RunState::Parked).await;
    let limits = kagent_core::workflow::budget::Limits { requests: Some(5), ..Default::default() };
    w.engine.switch_model(&id, "T1", "other::model", limits).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.class, t.attempts.len()), (TaskClass::Hard, 2));
    assert_eq!((t.attempts[0].model.as_deref(), t.attempts[1].worker.as_str(), t.attempts[1].model.as_deref()), (Some("p::strong"), "subagent:general", Some("other::model")), "the owner's pick is recorded; the worker is still the hard one");
    assert_eq!(w.model.of("Implement T1: Title T1").iter().map(|s| s.model.as_str()).collect::<Vec<_>>(), ["p::strong", "other::model"]);
    let rows = kagent_core::workflow::scorecard::rows_of(&run);
    let imp = rows.iter().find(|r| r.role == "implementer").unwrap();
    assert_eq!((imp.continued_other_model, imp.model.as_str(), imp.class), (true, "other::model", Some(TaskClass::Hard)));
}

#[tokio::test]
async fn a_definition_with_one_worker_shows_the_class_and_does_not_use_it() {
    let w = wf().await;
    script_both(&w);
    let id = gate_with(&w, "plan-implement-review", classed(&[("T1", json!("hard")), ("T2", json!("routine"))])).await;
    let gate = w.run(&id);
    let a = gate.definition.assigned(gate.tasks[0].class).unwrap();
    assert_eq!((gate.tasks[0].class, a.worker.as_str(), a.by_class, gate.definition.has_classes()), (TaskClass::Hard, "subagent:implementer", false, false));
    assert!(!w.model.of(PLAN)[0].users[0].contains("\"class\""), "the planner is not told about classes it cannot use");
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks.iter().all(|t| t.attempts[0].worker == "subagent:implementer"));
    assert!(run.report.contains("class: hard (not used: this workflow has one implementer worker)"), "{}", run.report);
    assert!(!run.report.contains("class: routine"), "a routine task of a one-worker workflow says nothing");
}

#[tokio::test]
async fn a_hard_task_can_go_to_a_coding_agent_and_a_routine_one_stays_with_the_subagent() {
    let (w, fake) = coded().await;
    w.defs.lock().unwrap().insert("mixed".into(), text("mixed", "", true, "    hard: {worker: {kind: coder, profile: claude-edit}}\n", 1));
    fake.play(Play::Report(&["a.rs"], "T2 by the coder"));
    script_both(&w);
    let id = gate_with(&w, "mixed", classed(&[("T1", json!("routine")), ("T2", json!("hard"))])).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let started = fake.started.lock().unwrap();
    assert_eq!(started.len(), 1, "one task went to the coder");
    assert!(started[0].text.contains("T2"), "{}", started[0].text);
    assert_eq!((run.tasks[0].attempts[0].worker.as_str(), run.tasks[1].attempts[0].worker.as_str()), ("subagent:implementer", "coder:claude-edit"));
    assert_eq!(w.model.of("Implement T1: Title T1").len(), 1);
    assert!(w.model.of("Implement T2: Title T2").is_empty(), "no subagent worked on the hard task");
}

#[tokio::test]
async fn a_routine_task_that_needed_many_rounds_is_said_so_and_never_promoted() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("two".into(), with_classes("two").replace("max_rounds: 3", "max_rounds: 5"));
    w.model.script("Implement T1: Title T1", vec![say("1"), fixed("2", "f1"), fixed("3", "f3"), fixed("4", "f5")]);
    w.model.script("Review T1: Title T1", vec![changes("a"), changes("b"), changes("c"), pass()]);
    let id = gate_with(&w, "two", classed(&[("T1", json!("routine"))])).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    assert_eq!((t.rounds.len(), t.class, t.attempts.len()), (4, TaskClass::Routine, 1));
    assert!(run.report.contains("this routine task needed 4 rounds"), "{}", run.report);
    assert!(w.model.of("Implement T1: Title T1").iter().all(|s| s.model == "p::cheap"), "every round stayed with the routine worker: nothing switched");
}

#[tokio::test]
async fn the_class_survives_a_restart() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("two".into(), with_classes("two"));
    let id = gate_with(&w, "two", classed(&[("T1", json!("hard")), ("T2", json!("nonsense"))])).await;
    w.engine.approve_plan(&id, Some(vec![edit("T1", None), edit("T2", Some("hard"))])).unwrap();
    let second: Arc<_> = restarted(&w);
    let run = second.get(&id).unwrap();
    assert_eq!(run.tasks.iter().map(|t| (t.class, t.class_by, t.class_fixed, t.class_note.is_some())).collect::<Vec<_>>(), [(TaskClass::Hard, ClassBy::Planner, true, false), (TaskClass::Hard, ClassBy::Owner, true, true)]);
}
