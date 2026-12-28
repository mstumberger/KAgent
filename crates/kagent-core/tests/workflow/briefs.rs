//! The briefs of the three roles and the implementer brief (moved from main.rs).

use super::*;

/// agent-loop.md F.2: the planner, the implementer and the reviewer are briefed with the template, and what the implementer
/// returns reaches the reviewer in four parts, `Verified: not stated` where it left one out.
#[tokio::test]
async fn the_three_roles_are_briefed_with_the_template_and_the_answer_is_read_in_its_parts() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("Result: changed a.rs\nVerified: cargo test, 12 passed\nNot verified: the UI\nOpen questions: none")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    w.model.script("Implement T2: Title T2", vec![say("changed b.rs")]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = planned(&w, &[("T1", &[], &["a.rs"]), ("T2", &["T1"], &["b.rs"])]).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_state(&id, RunState::Done).await;

    // The planner: the goal, the project, what done means (the plan block), what to return (the plan's form), no edits.
    let planner = &w.model.of(PLAN)[0].users[0];
    for part in ["Goal: Split this job into tasks", "What is already known:\n- the project folder is", "What done means (each line is checkable):\n- your last message holds the plan as ONE fenced json block", "What to return:\nThe plan as ONE fenced json block", "- you change nothing: read the project, do not edit it"] {
        assert!(planner.contains(part), "`{part}` in the planner's brief: {planner}");
    }
    // The implementer: the task, the done-when lines of the plan, the files, the dependencies with their source, the fixed four parts.
    let t2 = &w.model.of("Implement T2: Title T2")[0].users[0];
    for part in ["Goal: Your task T2: Title T2", "What is already known:", "(source: a task this one depends on)", "you are expected to touch: b.rs (source: the plan)", "What done means (each line is checkable):\n- T2 works", "Constraints (what must not be touched, what needs the owner):\n- change only what this task needs", "End your final answer with these four parts", "Budget: the limits of your profile."] {
        assert!(t2.contains(part), "`{part}` in the implementer's brief: {t2}");
    }
    // The first implementer's four parts are what the next one is told (T2 depends on T1) and what T1's reviewer reads.
    assert!(t2.contains("Result: changed a.rs | Verified: cargo test, 12 passed") || t2.contains("changed a.rs"), "{t2}");
    let r1 = &w.model.of("Review T1: Title T1")[0].users[0];
    assert!(r1.contains("the implementer's report: Result: changed a.rs | Verified: cargo test, 12 passed | Not verified: the UI | Open questions: none"), "{r1}");
    // T2's implementer said nothing of what it verified: the reviewer sees `not stated`.
    let r2 = &w.model.of("Review T2: Title T2")[0].users[0];
    assert!(r2.contains("Result: changed b.rs | Verified: not stated"), "{r2}");
}

/// A task with no `done_when` line cannot be briefed: the worker fails with the words of the refusal (the plan check makes it unreachable).
#[test]
fn an_implementer_brief_without_what_done_means_is_refused_with_what_is_missing() {
    use kagent_core::workflow::model::Task;
    let task: Task = serde_json::from_value(serde_json::json!({"id": "T1", "title": "t", "state": "waiting", "done_when": []})).unwrap();
    let err = kagent_core::workflow::prompts::implementer("goal", &task, "", &[], false, &Default::default(), &[]).unwrap_err();
    assert!(err.starts_with("not done: the brief lacks what done means (`done_when`)."), "{err}");
}

/// The run's limits reach the worker's brief in the engine's own unit (workflows.md section 17.10): requests and minutes, not "tool calls".
#[test]
fn an_implementer_brief_states_the_task_budget_in_requests_and_minutes() {
    use kagent_core::workflow::budget::Limits;
    use kagent_core::workflow::model::Task;
    let task: Task = serde_json::from_value(serde_json::json!({"id": "T1", "title": "t", "state": "waiting", "doneWhen": ["it works"]})).unwrap();
    let limits = Limits { requests: Some(40), tokens: None, minutes: Some(20) };
    let text = kagent_core::workflow::prompts::implementer("goal", &task, "", &[], false, &limits, &[]).unwrap();
    assert!(text.contains("Budget: at most 40 model requests, about 20 minutes."), "{text}");
    let none = kagent_core::workflow::prompts::implementer("goal", &task, "", &[], false, &Limits::default(), &[]).unwrap();
    assert!(none.contains("Budget: the limits of your profile."), "{none}");
}
