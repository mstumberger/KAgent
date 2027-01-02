//! H8 (workflows.md section 21, routes.md section 12.7): a worker the project's provider rule refuses is refused when the run starts,
//! at the plan gate (shown before approval, approval refused), at "Continue with another model", and when it would start; a coder only
//! runs with an explicit allow; the report names the rule. The rule here is a fake of the daemon's: models in `refused` are refused in
//! the project folder, coder profiles only when listed in `coders`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kagent_core::agent::children::external::CoderRequest;
use kagent_core::agent::project_rules::ProjectRules;
use kagent_core::workflow::{EngineError, RunState, StartRequest, TaskEdit};
use serde_json::json;

use super::budget::text;
use super::coder::{coded, Play};
use super::rig::*;

pub struct Rule {
    folder: String,
    refused: Vec<String>,
    coders: Mutex<Vec<String>>,
}

impl Rule {
    fn inside(&self, project: &str) -> bool {
        project.starts_with(&self.folder)
    }
}

impl ProjectRules for Rule {
    fn model(&self, project: &str, model_ref: &str) -> Option<String> {
        (self.inside(project) && self.refused.iter().any(|m| m == model_ref)).then(|| format!("not sent: project acme allows only local providers; {model_ref} is at Cloud (https://cloud.example)"))
    }
    fn coder(&self, project: &str, profile: &str) -> Option<String> {
        (self.inside(project) && !self.coders.lock().unwrap().iter().any(|c| c == profile)).then(|| format!("not started: project acme allows only local providers; the coding agent {profile} talks to its own provider and the rule does not allow it"))
    }
    fn restricts(&self, project: &str) -> Option<String> {
        self.inside(project).then(|| "project acme allows only local providers".to_string())
    }
}

pub fn ruled(w: &Wf, refused: &[&str], coders: &[&str]) -> Arc<Rule> {
    let folder = std::fs::canonicalize(&w.project).unwrap().display().to_string();
    let rule = Arc::new(Rule { folder, refused: refused.iter().map(|s| s.to_string()).collect(), coders: Mutex::new(coders.iter().map(|s| s.to_string()).collect()) });
    w.agent.set_project_rules(rule.clone());
    rule
}

fn start_req(w: &Wf, workflow: &str, models: HashMap<String, String>) -> StartRequest {
    StartRequest { workflow: workflow.into(), project: w.project.to_string_lossy().to_string(), goal: "two".into(), origin_session: None, ticket: None, models, schedule: None, attended: true, desk: false, trigger: None, event: None }
}

#[tokio::test]
async fn a_run_whose_fixed_worker_the_rule_refuses_does_not_start() {
    let w = wf().await;
    ruled(&w, &["p::cloud"], &[]);
    let models = HashMap::from([("reviewer".to_string(), "p::cloud".to_string())]);
    let e = w.engine.start_run(start_req(&w, "implement-review", models)).await.unwrap_err();
    assert!(matches!(&e, EngineError::Invalid(m) if m.starts_with("the reviewer (reviewer): not sent: project acme allows only local providers; p::cloud is at Cloud")), "{e}");
    assert!(w.engine.list(None).is_empty(), "nothing was made");
    assert!(w.model.tags().is_empty(), "no worker asked anything");
}

#[tokio::test]
async fn the_gate_shows_a_refused_second_worker_before_approval_and_approval_waits_for_a_change() {
    let w = wf().await;
    ruled(&w, &["p::strong"], &[]);
    let second = "    model: \"p::cheap\"\n    hard: {worker: {kind: subagent, profile: general}, model: \"p::strong\"}\n";
    w.defs.lock().unwrap().insert("two".into(), text("two", "", true, second, 1));
    let tasks = json!({"summary": "s", "tasks": [
        {"id": "T1", "title": "Title T1", "description": "do T1", "done_when": ["T1 works"], "depends_on": [], "files": [], "class": "routine"},
        {"id": "T2", "title": "Title T2", "description": "do T2", "done_when": ["T2 works"], "depends_on": [], "files": [], "class": "hard"}]});
    w.model.script("Plan: two", vec![say(&format!("```json\n{tasks}\n```"))]);
    for t in ["T1", "T2"] {
        w.model.script(&format!("Implement {t}: Title {t}"), vec![say(&format!("{t} changed"))]);
        w.model.script(&format!("Review {t}: Title {t}"), vec![pass()]);
    }
    let id = w.engine.start_run(start_req(&w, "two", HashMap::new())).await.unwrap().id;
    let run = w.until_state(&id, RunState::AwaitingApproval).await;
    let view = w.engine.rule_view(&run);
    assert_eq!(view["text"], "project acme allows only local providers");
    assert_eq!(view["refused"], json!([{"task": "T2", "role": "implementer", "worker": "general", "why": "not sent: project acme allows only local providers; p::strong is at Cloud (https://cloud.example)"}]));
    let e = w.engine.approve_plan(&id, None).unwrap_err();
    assert!(matches!(&e, EngineError::Conflict(m) if m.contains("T2 implementer (general): not sent: project acme")), "{e}");
    assert_eq!(w.run(&id).state, RunState::AwaitingApproval, "still at the gate");
    // The owner makes T2 routine: nothing is refused and the run goes on.
    let edits = vec![TaskEdit { id: "T1".into(), title: None, class: None, assignee: None }, TaskEdit { id: "T2".into(), title: None, class: Some("routine".into()), assignee: None }];
    w.engine.approve_plan(&id, Some(edits)).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.report.contains("Provider rule: project acme allows only local providers; every request of this run went through it"), "{}", run.report);
    assert!(!w.model.seen.lock().unwrap().iter().any(|s| s.model == "p::strong"), "the refused model was never asked");
    assert!(w.engine.rule_view(&run)["refused"].as_array().unwrap().is_empty(), "an ended run lists nothing to fix");
}

#[tokio::test]
async fn a_coder_worker_runs_only_with_an_explicit_allow_and_is_refused_again_where_it_starts() {
    let (w, fake) = coded().await;
    let rule = ruled(&w, &[], &[]);
    let e = w.engine.start_run(start_req(&w, "coded", HashMap::new())).await.unwrap_err();
    assert!(e.to_string().contains("the implementer (claude-edit): not started: project acme allows only local providers; the coding agent claude-edit talks to its own provider"), "{e}");
    assert!(fake.started.lock().unwrap().is_empty(), "no process was started");
    // Refused again by `start_coder` itself (a rule set after the run started, or the `coder_run` tool).
    let parent = w.store.create("t").await.unwrap().id;
    let profile = w.agent.coder_profile("claude-edit").unwrap();
    let req = CoderRequest { parent, description: "job".into(), prompt: "do it".into(), profile, project: w.project.clone(), model: None, resume: None, isolation: Default::default(), no_digest: false };
    let e = w.agent.start_coder(req).await.unwrap_err();
    assert!(format!("{e:#}").starts_with("not started: project acme"), "{e:#}");
    assert!(fake.started.lock().unwrap().is_empty());
    // With the owner's explicit allow it runs.
    rule.coders.lock().unwrap().push("claude-edit".into());
    fake.play(Play::Report(&["src/a.rs"], "changed a.rs"));
    w.model.script("Review T1: two", vec![pass()]);
    let id = w.engine.start_run(start_req(&w, "coded", HashMap::new())).await.unwrap().id;
    w.until_state(&id, RunState::Done).await;
    assert_eq!(fake.started.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_subagent_with_a_refused_model_is_refused_before_it_exists_and_another_project_is_not_touched() {
    use kagent_core::agent::children::{ChildRequest, Profile};
    let w = wf().await;
    ruled(&w, &["p::cloud"], &[]);
    let parent = w.store.create("t").await.unwrap().id;
    w.agent.set_project(&parent, Some(std::fs::canonicalize(&w.project).unwrap().display().to_string())).await.unwrap();
    let req = |model: &str| ChildRequest { parent: parent.clone(), description: "look".into(), prompt: "look".into(), profile: Profile::general(), model: Some(model.into()), worker: false, no_digest: false, strong: None };
    let before = w.store.list().await.unwrap().len();
    let e = w.agent.start_child(req("p::cloud")).await.unwrap_err();
    assert!(format!("{e:#}").starts_with("not sent: project acme"), "{e:#}");
    assert_eq!(w.store.list().await.unwrap().len(), before, "no child session was made");
    let other = w.store.create("t").await.unwrap().id;
    assert!(w.agent.rule_refuses_model(None, "p::cloud").is_none());
    let _ = other;
}

#[tokio::test]
async fn continue_with_another_model_refuses_a_model_the_rule_refuses() {
    use kagent_core::workflow::budget::Limits;
    use kagent_core::workflow::EngineConfig;
    let w = wf().await;
    w.engine.set_config(EngineConfig { park_chunk: std::time::Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("capped".into(), text("capped", "budget:\n  task: {requests: 2}\n", false, "", 1));
    w.model.script("Implement T1: build the thing", vec![call("probe_a"), call("probe_a"), say("done")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("capped", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    ruled(&w, &["other::model"], &[]);
    let raise = Limits { requests: Some(6), ..Default::default() };
    let e = w.engine.switch_model(&id, "T1", "other::model", raise).unwrap_err();
    assert!(matches!(&e, EngineError::Invalid(m) if m.starts_with("not sent: project acme allows only local providers; other::model")), "{e}");
    assert!(!w.task(&id, "T1").models.contains_key("implementer"), "nothing changed");
}
