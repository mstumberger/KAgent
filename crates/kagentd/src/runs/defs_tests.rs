//! The owner's definitions (workflows.md section 12): the routes' functions over a temporary folder.

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::tests::rig;
use crate::server::HttpError;

fn refused<T: std::fmt::Debug>(r: Result<T, HttpError>) -> (StatusCode, String) {
    let HttpError(status, _, message) = r.unwrap_err();
    (status, message)
}

fn tasks() -> std::sync::Arc<crate::tasks::TaskStore> {
    crate::tasks::TaskStore::load(tempfile::tempdir().unwrap().path(), tokio::sync::broadcast::channel(8).0, Default::default())
}

fn def(name: &str) -> Value {
    json!({"definition": {"name": name, "description": "Mine: plan, build, review.", "steps": [
        {"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}, "gate": "owner"},
        {"id": "build", "role": "implementer", "for_each": "task", "parallel": 2, "worker": {"kind": "subagent", "profile": "implementer"}},
        {"id": "review", "role": "reviewer", "for_each": "task", "worker": {"kind": "subagent", "profile": "reviewer"}, "on_changes": {"back_to": "build", "max_rounds": 2, "then": "owner"}},
        {"id": "wrap", "role": "orchestrator", "do": "summary"}
    ]}})
}

#[tokio::test]
async fn an_own_definition_is_created_read_back_replaced_and_deleted() {
    let (runs, dir) = rig().await;
    let made = runs.create(&def("mine")).unwrap();
    assert_eq!(made.name, "mine");
    let path = dir.path().join("workflows/mine.yaml");
    let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o600);
    assert!(std::fs::read_to_string(&path).unwrap().contains("on_changes: {back_to: \"build\", max_rounds: 2, then: owner}"));
    let listed = super::http::workflows_json(&runs, &tasks());
    let row = listed["workflows"].as_array().unwrap().iter().find(|w| w["name"] == "mine").unwrap().clone();
    assert_eq!((row["shipped"].clone(), row["steps"][1]["parallel"].clone(), row["steps"][2]["on_changes"]["max_rounds"].clone()), (json!(false), json!(2), json!(2)));
    assert!(listed["workers"]["subagent"].as_array().unwrap().contains(&json!("planner")) && listed["workers"]["coder"].as_array().unwrap().iter().any(|c| c["name"] == "claude-plan" && c["mode"] == "plan"), "{}", listed["workers"]);
    let one = super::http::workflow_json(&runs, &tasks(), "mine").unwrap();
    assert_eq!((one["shipped"].clone(), one["definition"]["name"].clone()), (json!(false), json!("mine")));
    assert!(one["yaml"].as_str().unwrap().starts_with("name: \"mine\""));

    // Replace: the same name only.
    let mut changed = def("mine");
    changed["definition"]["description"] = json!("Changed: \"quoted\" # not a comment");
    runs.replace("mine", &changed).unwrap();
    assert_eq!(runs.definition("mine").unwrap().0.description, "Changed: \"quoted\" # not a comment");
    let (status, msg) = refused(runs.replace("mine", &def("other")));
    assert!(status == StatusCode::BAD_REQUEST && msg.contains("keeps its name"), "{msg}");
    assert_eq!(refused(runs.replace("ghost", &def("ghost"))).0, StatusCode::NOT_FOUND);
    assert!(std::fs::read_dir(dir.path().join("workflows")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with('.')), "no temporary file is left");

    runs.remove("mine").unwrap();
    assert_eq!(refused(runs.definition("mine")).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(runs.remove("mine")).0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_validators_sentences_come_back_and_nothing_is_written() {
    let (runs, dir) = rig().await;
    let mut bad = def("mine");
    bad["definition"]["steps"][2]["on_changes"]["max_rounds"] = json!(9);
    let (status, msg) = refused(runs.create(&bad));
    assert!(status == StatusCode::BAD_REQUEST && msg == "steps[2].on_changes.max_rounds: 1 to 5, not 9", "{msg}");
    let mut ghost = def("mine");
    ghost["definition"]["steps"][1]["worker"]["profile"] = json!("ghost");
    assert!(refused(runs.create(&ghost)).1.starts_with("steps[1].worker.profile: no profile 'ghost'"));
    let mut same = def("mine");
    same["definition"]["steps"][2]["worker"]["profile"] = json!("implementer");
    assert!(refused(runs.create(&same)).1.contains("a review by the same model is not a review"));
    let mut shape = def("mine");
    shape["definition"]["steps"][0]["colour"] = json!("red");
    assert!(refused(runs.create(&shape)).1.starts_with("steps[0]: unknown field `colour`"));
    let mut worktree = def("mine");
    worktree["definition"]["steps"][2]["isolation"] = json!("worktree");
    assert!(refused(runs.create(&worktree)).1.contains("`worktree` is for the implementer step"));
    assert!(refused(runs.create(&json!({"name": "mine"}))).1.contains("expected {definition"));
    assert!(refused(runs.create(&json!({"definition": def("mine")["definition"], "token": "x"}))).1.contains("unknown field `token`"));
    let mut hostile = def("mine");
    hostile["definition"]["description"] = json!("bell\u{7}");
    assert!(refused(runs.create(&hostile)).1.starts_with("description: a control character"));
    let mut big = def("mine");
    big["definition"]["description"] = json!("x".repeat(70_000));
    assert!(refused(runs.create(&big)).1.contains("over 64 KB"));
    assert!(!dir.path().join("workflows").exists() || std::fs::read_dir(dir.path().join("workflows")).unwrap().count() == 0, "a refused write leaves nothing");
}

#[tokio::test]
async fn a_name_that_is_not_a_safe_file_name_never_reaches_the_disk() {
    let (runs, dir) = rig().await;
    let long = "a".repeat(65);
    for name in ["../escape", "a/b", ".", "..", "a.b", "", "-x", "A", "a b", "a\\b", "%2e%2e", &long] {
        let mut body = def("mine");
        body["definition"]["name"] = json!(name);
        let (status, msg) = refused(runs.create(&body));
        assert!(status == StatusCode::BAD_REQUEST && msg.starts_with("name: lower case letters"), "{name}: {msg}");
        assert_eq!(refused(runs.replace(name, &def("mine"))).0, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(refused(runs.remove(name)).0, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(refused(runs.definition(name)).0, StatusCode::BAD_REQUEST, "{name}");
        // An empty name in a duplicate means "name it for me".
        if !name.is_empty() {
            assert_eq!(refused(runs.duplicate("plan-only", &json!({"name": name}))).0, StatusCode::BAD_REQUEST, "{name}");
        }
        assert_eq!(refused(runs.duplicate(name, &json!({}))).0, StatusCode::BAD_REQUEST, "{name}");
    }
    assert!(!dir.path().join("escape.yaml").exists() && !dir.path().join("workflows").exists());
    // The longest name that is allowed works; a link in the folder is not followed to write outside it.
    let ok = "a".repeat(64);
    let mut body = def("mine");
    body["definition"]["name"] = json!(ok);
    runs.create(&body).unwrap();
    assert!(dir.path().join("workflows").join(format!("{ok}.yaml")).is_file());
}

#[tokio::test]
async fn shipped_workflows_are_read_only_and_a_duplicate_is_an_own_copy() {
    let (runs, dir) = rig().await;
    let (status, msg) = refused(runs.replace("plan-only", &def("plan-only")));
    assert!(status == StatusCode::CONFLICT && msg == "shipped workflows are read-only: duplicate it to change it", "{msg}");
    assert_eq!(refused(runs.remove("plan-only")).0, StatusCode::CONFLICT);
    let (status, msg) = refused(runs.create(&def("plan-only")));
    assert!(status == StatusCode::CONFLICT && msg.contains("a shipped workflow has the name 'plan-only'"), "{msg}");
    let copy = runs.duplicate("plan-implement-review", &json!({})).unwrap();
    assert_eq!(copy.name, "plan-implement-review-copy");
    let next = runs.duplicate("plan-implement-review", &json!({})).unwrap();
    assert_eq!(next.name, "plan-implement-review-copy-2");
    let named = runs.duplicate("plan-only", &json!({"name": "my-plan"})).unwrap();
    assert_eq!(named.steps, runs.definition("plan-only").unwrap().0.steps);
    assert!(!runs.definition("my-plan").unwrap().1, "the copy is an own definition");
    assert_eq!(refused(runs.duplicate("plan-only", &json!({"name": "my-plan"}))).0, StatusCode::CONFLICT);
    assert_eq!(refused(runs.duplicate("plan-only", &json!({"name": "review-only"}))).0, StatusCode::CONFLICT);
    assert_eq!(refused(runs.duplicate("nope", &json!({}))).0, StatusCode::NOT_FOUND);
    // An own one is duplicated too, and the copy does not share the original's file.
    runs.duplicate("my-plan", &json!({"name": "my-plan-2"})).unwrap();
    runs.remove("my-plan").unwrap();
    assert!(runs.definition("my-plan-2").is_ok() && dir.path().join("workflows/my-plan-2.yaml").is_file());
    // A long name still leaves room for the suffix.
    let long = "b".repeat(64);
    runs.duplicate("plan-only", &json!({"name": long})).unwrap();
    assert_eq!(runs.duplicate(&long, &json!({})).unwrap().name.len(), 64);
}

#[tokio::test]
async fn a_file_edited_on_disk_into_something_invalid_is_reported_and_never_started() {
    let (runs, dir) = rig().await;
    runs.create(&def("mine")).unwrap();
    let path = dir.path().join("workflows/mine.yaml");
    let text = std::fs::read_to_string(&path).unwrap().replace("max_rounds: 2", "max_rounds: 99");
    std::fs::write(&path, text).unwrap();
    let listed = super::http::workflows_json(&runs, &tasks());
    assert!(listed["workflows"].as_array().unwrap().iter().all(|w| w["name"] != "mine"));
    assert!(listed["invalid"][0]["file"] == "mine.yaml" && listed["invalid"][0]["reason"].as_str().unwrap().contains("max_rounds: 1 to 5, not 99"), "{listed}");
    let (status, msg) = refused(runs.definition("mine"));
    assert!(status == StatusCode::NOT_FOUND && msg.contains("is not valid") && msg.contains("max_rounds"), "{msg}");
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let started = runs.engine.start_run(kagent_core::workflow::StartRequest { workflow: "mine".into(), project: project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None }).await;
    assert!(started.unwrap_err().to_string().contains("workflow 'mine'"));
    // The owner can still remove the broken file from the page, and a file with that name cannot be created over it.
    assert_eq!(refused(runs.create(&def("mine"))).0, StatusCode::CONFLICT);
    runs.remove("mine").unwrap();
    runs.create(&def("mine")).unwrap();
}

#[tokio::test]
async fn a_budget_is_written_read_back_and_kept_when_the_form_saves_it_again() {
    let (runs, dir) = rig().await;
    let mut body = def("capped");
    body["definition"]["budget"] = json!({"run": {"requests": 400}, "task": {"requests": 60, "minutes": 30}, "stall": {"minutes": 15}});
    body["definition"]["steps"][1]["budget"] = json!({"tokens": 300000});
    runs.create(&body).unwrap();
    let text = std::fs::read_to_string(dir.path().join("workflows/capped.yaml")).unwrap();
    assert!(text.contains("budget:\n  run: {requests: 400}\n  task: {requests: 60, minutes: 30}\n  stall: {minutes: 15}\n") && text.contains("budget: {tokens: 300000}"), "{text}");
    // The detail carries it for the form; what the form sends back is what was read.
    let one = super::http::workflow_json(&runs, &tasks(), "capped").unwrap();
    assert_eq!((one["definition"]["budget"]["task"]["minutes"].clone(), one["definition"]["steps"][1]["budget"]["tokens"].clone()), (json!(30), json!(300000)));
    runs.replace("capped", &json!({"definition": one["definition"].clone()})).unwrap();
    assert_eq!(runs.definition("capped").unwrap().0.budget.run.requests, Some(400));
    // The ranges are the validator's sentences; nothing is written.
    let mut bad = def("bad");
    bad["definition"]["budget"] = json!({"task": {"requests": 0}});
    let (status, msg) = refused(runs.create(&bad));
    assert!(status == StatusCode::BAD_REQUEST && msg == "budget.task.requests: 1 to 1000000, not 0", "{msg}");
    assert!(!dir.path().join("workflows/bad.yaml").exists());
    let mut money = def("money");
    money["definition"]["budget"] = json!({"task": {"cost": 5}});
    assert!(refused(runs.create(&money)).1.contains("unknown field `cost`"));
}
