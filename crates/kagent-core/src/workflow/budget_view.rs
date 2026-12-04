//! What the run page shows of the budgets (workflows.md section 17.8): the limits that apply now and what is used, from the same functions
//! the gate uses, so the page, `workflow_status` and the report show what is enforced. Minutes of a worker that runs now are added when it ends.

use serde_json::{json, Value};

use super::budget::{run_limits, task_limits, Limits, Unit, Used};
use super::budget_warn::level_of;
use super::definition::Role;
use super::model::{Run, TaskState};

/// `warned`: the highest threshold (70 or 90) announced for each limited unit, at the limit it has now (section 17.12).
fn row(run: &Run, task: &str, limits: &Limits, used: &Used) -> Value {
    let warned: serde_json::Map<String, Value> = Unit::ALL.iter().filter_map(|u| level_of(run, task, *u, limits.get(*u)?).map(|l| (u.word().to_string(), json!(l)))).collect();
    json!({"limits": limits, "used": {"requests": used.requests, "tokens": used.tokens, "seconds": used.seconds}, "warned": warned})
}

/// `null` when the definition sets nothing and nothing was raised.
pub fn view(run: &Run) -> Value {
    let stall = run.definition.budget.stall;
    let tasks: serde_json::Map<String, Value> = run
        .tasks
        .iter()
        .filter_map(|t| {
            // The limits for the role the task works as now (the reviewer's while it is in review).
            let role = if t.state == TaskState::InReview { Role::Reviewer } else { Role::Implementer };
            let limits = task_limits(run, &t.id, role);
            (!limits.is_none()).then(|| (t.id.clone(), row(run, &t.id, &limits, &Used::of(&t.usage, 0))))
        })
        .collect();
    let limits = run_limits(run);
    if limits.is_none() && tasks.is_empty() && stall.is_none() {
        return Value::Null;
    }
    json!({"run": row(run, "", &limits, &Used::of(&run.usage, 0)), "tasks": tasks, "stall": if stall.is_none() { Value::Null } else { json!(stall) }})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::budget::Stall;
    use crate::workflow::model::Task;

    fn run_with(budget: &str) -> Run {
        let text = include_str!("../../../../workflows/plan-implement-review.yaml").replace("steps:", &format!("{budget}steps:"));
        let def = crate::workflow::Definition::parse(&text, "plan-implement-review", &|_, _| true).unwrap();
        let now = chrono::Utc::now();
        let mut run: Run = serde_json::from_value(json!({
            "id": "r", "workflow": "w", "definition": def, "project": "/p", "goal": "g", "title": "g", "state": "working", "runSession": "s", "createdAt": now, "updatedAt": now
        }))
        .unwrap();
        let mut t = Task::new("T1", "one");
        t.usage.requests = Some(4);
        run.tasks.push(t);
        run
    }

    #[test]
    fn nothing_is_shown_when_nothing_is_limited_and_the_numbers_are_the_gates_when_something_is() {
        assert_eq!(view(&run_with("")), Value::Null);
        let mut run = run_with("budget:\n  run: {requests: 40}\n  task: {requests: 10, minutes: 5}\n  stall: {minutes: 15}\n");
        let v = view(&run);
        assert_eq!((v["run"]["limits"]["requests"].clone(), v["tasks"]["T1"]["limits"]["minutes"].clone(), v["tasks"]["T1"]["used"]["requests"].clone(), v["stall"]["minutes"].clone()), (json!(40), json!(5), json!(4), json!(15)));
        run.raised.tasks.insert("T1".into(), Limits { requests: Some(30), ..Default::default() });
        assert_eq!(view(&run)["tasks"]["T1"]["limits"], json!({"requests": 30, "minutes": 5}), "a raise shows, beside the default's other units");
        assert!(Stall::default().is_none());
    }
}
