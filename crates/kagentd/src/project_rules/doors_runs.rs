//! Another project's runs follow its rule (workflows.md, routes.md section 12.11): `workflow_status` leaves out the runs of a project
//! whose rule refuses the turn's models, by id too (the words of an id that does not exist), and what a model of another project is
//! sent in its request never holds a run's title, task title, question or report.

use std::path::Path;
use std::sync::Arc;

use kagent_core::agent::Agent;
use kagent_core::content_rule::ContentRules;
use kagent_core::workflow::{shipped, Engine, RunState};
use serde_json::{json, Value};

use super::doors::{doors, scope, Doors, LOCAL, REMOTE};

const ACME_ID: &str = "run_acme0001";
const BETA_ID: &str = "run_beta0001";

fn run(id: &str, project: &str, title: &str) -> Value {
    let def = shipped::all(&|_, _| true).into_iter().find(|d| d.name == "plan-implement-review").unwrap();
    json!({
        "id": id, "workflow": "plan-implement-review", "definition": serde_json::to_value(def).unwrap(), "project": project,
        "goal": title, "title": title, "state": serde_json::to_value(RunState::Done).unwrap(), "runSession": "s",
        "tasks": [{"id": "T1", "title": format!("Task of {title}"), "state": "done"}],
        "questions": [{"id": "q_000001", "task": "T1", "text": format!("Question of {title}"), "state": "answered", "blocking": false, "options": [], "answer": "an answer", "answeredBy": "owner", "askedAt": "2030-01-01T10:00:00Z"}],
        "report": format!("Report of {title}"),
        "createdAt": "2030-01-01T10:00:00Z", "updatedAt": "2030-01-01T10:00:00Z"
    })
}

/// An engine over two finished runs on disk: one of acme (under the rule) and one of beta.
pub(super) fn engine(agent: &Arc<Agent>, dir: &Path, acme: &str, beta: &str, rules: &Arc<ContentRules>) -> Arc<Engine> {
    for (id, project, title) in [(ACME_ID, acme, "Rewire the zebrahollow lever"), (BETA_ID, beta, "Water the beta garden")] {
        serde_json::from_value::<kagent_core::workflow::Run>(run(id, project, title)).unwrap();
        let folder = dir.join("runs").join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("run.json"), serde_json::to_vec(&run(id, project, title)).unwrap()).unwrap();
    }
    let engine = Engine::new(agent.clone(), dir.join("runs"), Arc::new(|_| None), Arc::new(|name| Err(format!("no workflow '{name}'"))));
    assert_eq!(engine.recover(), 2, "both runs were read");
    engine.set_content_rules(rules.clone());
    engine
}

/// No text of the run. The id the model itself passed comes back in "no run 'id'", as for any id, so it is not looked for in answers by id.
fn clean(text: &str) -> bool {
    !text.contains("zebrahollow") && !text.contains("Question of") && !text.contains("Report of")
}

#[tokio::test]
async fn a_turn_the_rule_refuses_is_sent_nothing_of_the_project_runs() {
    let d = doors(json!({"mode": "localOnly"})).await;
    d.turn(None, REMOTE, "workflow_status", json!({})).await;
    let told = Doors::told(&d.remote);
    assert!(told.contains("Water the beta garden") && told.contains(BETA_ID), "the list reached the model: {told}");
    assert!(clean(&Doors::sent(&d.remote)) && !Doors::sent(&d.remote).contains(ACME_ID), "the remote provider got a run of acme: {}", Doors::sent(&d.remote));
    d.turn(None, REMOTE, "workflow_status", json!({"run": ACME_ID})).await;
    let told = Doors::told(&d.remote);
    assert!(told.contains("no run"), "{told}");
    assert!(clean(&Doors::sent(&d.remote)), "by id");
    d.turn(None, LOCAL, "workflow_status", json!({"run": ACME_ID})).await;
    let told = Doors::told(&d.local);
    assert!(told.contains("Rewire the zebrahollow lever") && told.contains("Task of Rewire"), "an allowed turn: {told}");
}

#[tokio::test]
async fn its_own_project_and_a_broken_rule() {
    let d = doors(json!({"mode": "localOnly"})).await;
    let by_id = json!({"run": ACME_ID});
    let (_, own) = d.call("workflow_status", "s-acme", Some(scope(Some(&d.acme), &[REMOTE])), by_id.clone()).await;
    assert!(own.contains("zebrahollow"), "{own}");
    let (_, none) = d.call("workflow_status", "no-turn", None, by_id.clone()).await;
    assert!(clean(&none), "no scope: {none}");
    d.break_rules();
    let (_, broken) = d.call("workflow_status", "s-local", Some(scope(None, &[LOCAL])), by_id).await;
    assert!(clean(&broken), "fail closed: {broken}");
}
