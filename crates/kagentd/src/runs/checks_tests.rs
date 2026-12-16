//! The owner's routes of the check commands (workflows.md section 16.3 and 16.7): a waiting run, its approval by the exact set,
//! the list and revoke, the refusals of Telegram and of a definition with a root command. Harmless commands only; nothing runs here.

use axum::http::StatusCode;
use kagent_core::workflow::RunState;
use serde_json::json;

use super::tests::rig;
use super::{checks, http};
use crate::server::HttpError;

const CHK: &str = "name: chk\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\nchecks:\n  - name: unit\n    argv: [sh, -c, \"echo 'it works'\"]\n";

fn status<T: std::fmt::Debug>(r: Result<T, HttpError>) -> (StatusCode, String) {
    let HttpError(s, _, m) = r.unwrap_err();
    (s, m)
}

#[tokio::test]
async fn the_owner_approves_the_exact_commands_of_a_waiting_run_then_lists_and_revokes_them() {
    let (runs, dir) = rig().await;
    std::fs::create_dir_all(dir.path().join("workflows")).unwrap();
    std::fs::write(dir.path().join("workflows/chk.yaml"), CHK).unwrap();
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let body = json!({"workflow": "chk", "project": project.to_string_lossy(), "goal": "g"});
    let run = http::start(&runs.engine, &body, true).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingChecks);
    let shown = serde_json::to_value(&run).unwrap();
    assert_eq!(shown["state"], "awaiting_checks");
    assert_eq!(shown["pendingChecks"][0]["argv"], json!(["sh", "-c", "echo 'it works'"]), "verbatim");
    assert_eq!(http::summary(&run)["needsOwner"], true);
    // The body is the set the card showed, nothing else.
    assert_eq!(status(checks::approve_run(&runs.engine, &run.id, &json!({"all": true}))).0, StatusCode::BAD_REQUEST);
    assert_eq!(status(checks::approve_run(&runs.engine, &run.id, &json!({"hashes": ["x"]}))), (StatusCode::CONFLICT, "the commands changed: read the card again".into()));
    assert_eq!(status(checks::approve_run(&runs.engine, "run_nope", &json!({"hashes": []}))).0, StatusCode::NOT_FOUND);
    let hash = run.pending_checks[0].hash.clone();
    let after = checks::approve_run(&runs.engine, &run.id, &json!({"hashes": [hash]})).unwrap();
    assert_ne!(after.state, RunState::AwaitingChecks);
    assert_eq!(status(checks::approve_run(&runs.engine, &run.id, &json!({"hashes": [hash]}))).0, StatusCode::CONFLICT);
    // Stored in KAgent's config folder, never in the project.
    let file = dir.path().join("check-approvals.json");
    assert!(file.exists() && !project.join("check-approvals.json").exists() && !project.join(".kagent").exists());
    let list = checks::list_json(&runs.engine).unwrap();
    let a = &list["approvals"][0];
    assert_eq!((a["name"].as_str(), a["argv"].clone(), a["project"].as_str()), (Some("unit"), json!(["sh", "-c", "echo 'it works'"]), Some(std::fs::canonicalize(&project).unwrap().to_str().unwrap())));
    let id = a["id"].as_str().unwrap().to_string();
    checks::revoke_one(&runs.engine, &id).unwrap();
    assert_eq!(status(checks::revoke_one(&runs.engine, &id)).0, StatusCode::NOT_FOUND);
    assert_eq!(checks::list_json(&runs.engine).unwrap()["approvals"], json!([]));
    runs.engine.stop_run(&run.id).await.ok();
    // Telegram cannot be shown the card: the run does not start, and says why.
    let (s, m) = status(http::start(&runs.engine, &body, false).await);
    assert!(s == StatusCode::CONFLICT && m.contains("not approved for this project") && m.contains("Runs page"), "{s} {m}");
}

#[tokio::test]
async fn a_definition_with_a_root_or_destructive_check_is_refused_with_the_field() {
    let (runs, _dir) = rig().await;
    let mut def: serde_json::Value = serde_json::to_value(kagent_core::workflow::Definition::parse(CHK, "chk", &|_, _| true).unwrap()).unwrap();
    def["name"] = json!("mine");
    for (argv, why) in [(json!(["sudo", "make", "test"]), "runs a program as root"), (json!(["sh", "-c", "rm -rf ~"]), "looks destructive")] {
        def["checks"][0]["argv"] = argv.clone();
        let (s, m) = status(runs.create(&json!({"definition": def})));
        assert!(s == StatusCode::BAD_REQUEST && m.starts_with("checks[0].argv: it ") && m.contains(why), "{argv}: {m}");
    }
    def["checks"][0]["argv"] = json!(["make", "test"]);
    def["checks"][0]["env"] = json!(["KAGENT_TOKEN"]);
    assert!(status(runs.create(&json!({"definition": def}))).1.starts_with("checks[0].env"));
    def["checks"][0]["env"] = json!(["SSH_AUTH_SOCK"]);
    let made = runs.create(&json!({"definition": def})).unwrap();
    assert_eq!(made.checks[0].env, ["SSH_AUTH_SOCK"]);
}

/// workflows.md section 23.8: the owner's sandbox route sets a project's policy, refuses a grant on the deny list with its reason, and
/// the state says whether the sandbox is there.
#[tokio::test]
async fn the_owner_sets_a_projects_sandbox_and_a_denied_grant_is_refused_with_its_reason() {
    let (runs, dir) = rig().await;
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let p = project.to_string_lossy().to_string();
    let view = checks::sandbox_json(&runs.engine).await.unwrap();
    assert!(view["state"]["available"].is_boolean() && view["deny"].as_array().unwrap().iter().any(|d| d.as_str().unwrap().ends_with("/.ssh")));
    assert!(view["protects"].as_str().unwrap().contains("cannot read your home folder") && view["notProtected"].as_str().unwrap().contains("A worker's other tools"));
    // Paths of the deny list that are not the owner's files (the real home folder is never touched by a test).
    for (g, why) in [("/", "whole system"), ("/proc", "never sees"), (p.as_str(), "project")] {
        let (s, m) = status(checks::set_policy(&runs.engine, &json!({"project": p, "mode": "sandboxed", "grants": [g]})));
        assert!(s == StatusCode::BAD_REQUEST && m.contains(why), "{g}: {s} {m}");
    }
    assert_eq!(status(checks::set_policy(&runs.engine, &json!({"project": p, "mode": "open"}))).0, StatusCode::BAD_REQUEST);
    assert_eq!(status(checks::set_policy(&runs.engine, &json!({"project": "/no/such/folder", "mode": "sandboxed"}))).0, StatusCode::BAD_REQUEST);
    let row = checks::set_policy(&runs.engine, &json!({"project": p, "mode": "unsandboxed"})).unwrap();
    assert_eq!((row["mode"].as_str(), row["set"].as_bool()), (Some("unsandboxed"), Some(true)));
    let view = checks::sandbox_json(&runs.engine).await.unwrap();
    assert_eq!(view["projects"][0]["mode"], "unsandboxed");
    // Stored in KAgent's protected file, never in the project.
    assert!(std::fs::read_to_string(dir.path().join("check-approvals.json")).unwrap().contains("unsandboxed") && !project.join(".kagent").exists());
    // What the workers may do (workflows.md section 29.3): set on the same route, kept when a later body leaves it out.
    let row = checks::set_policy(&runs.engine, &json!({"project": p, "mode": "sandboxed", "workerNetwork": true, "coderSandbox": true})).unwrap();
    assert_eq!((row["workerNetwork"].as_bool(), row["coderSandbox"].as_bool(), row["mode"].as_str()), (Some(true), Some(true), Some("sandboxed")));
    let row = checks::set_policy(&runs.engine, &json!({"project": p, "mode": "sandboxed", "coderSandbox": false})).unwrap();
    assert_eq!((row["workerNetwork"].as_bool(), row["coderSandbox"].as_bool()), (Some(true), Some(false)));
    assert_eq!(status(checks::set_policy(&runs.engine, &json!({"project": p, "mode": "sandboxed", "workerNetwork": "yes"}))).0, StatusCode::BAD_REQUEST);
}
