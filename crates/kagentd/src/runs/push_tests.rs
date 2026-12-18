//! The push step in the daemon (workflows.md section 30): off by default for a file, a saved definition and a start; the owner's route
//! answers a card; nothing else does. The pushes themselves are tested in the core against bare remotes of the tests.

use std::sync::Arc;

use axum::http::StatusCode;
use kagent_core::workflow::model::{Round, TaskTree};
use kagent_core::workflow::push_names::PushPolicy;
use kagent_core::workflow::push_step::{PushEntry, PushState};
use kagent_core::workflow::RunState;
use serde_json::json;

use super::tests::{rig, rig_seeded, sample, task, NoModel};
use super::{http, push};
use crate::server::HttpError;

const PUSHES: &str = "name: ship\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    isolation: worktree\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: push\n    role: orchestrator\n    do: push\n  - id: wrap\n    role: orchestrator\n    do: summary\n";
const OFF: &str = "steps[2].do: push needs Settings -> Workflows -> Push (workflows.push.enabled), which is off";

fn status<T: std::fmt::Debug>(r: Result<T, HttpError>) -> (StatusCode, String) {
    let HttpError(s, _, m) = r.unwrap_err();
    (s, m)
}

#[tokio::test]
async fn with_pushing_off_a_push_step_is_not_valid_in_a_file_a_save_or_a_start() {
    let (runs, dir) = rig().await;
    std::fs::create_dir_all(dir.path().join("workflows")).unwrap();
    std::fs::write(dir.path().join("workflows/ship.yaml"), PUSHES).unwrap();
    let (defs, invalid) = runs.workflows();
    assert!(!defs.iter().any(|(d, _)| d.name == "ship"));
    assert_eq!(invalid.iter().find(|i| i.file == "ship.yaml").map(|i| i.reason.as_str()), Some(OFF));
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let body = json!({"workflow": "ship", "project": project.to_string_lossy(), "goal": "g"});
    let (s, m) = status(http::start(&runs.engine, &body, true).await);
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(m.contains("no workflow 'ship'") || m.contains(OFF), "{m}");
    let def = kagent_core::workflow::Definition::parse(&PUSHES.replace("name: ship", "name: other"), "other", &|_, _| true).unwrap();
    let (s, m) = status(runs.create(&json!({"definition": serde_json::to_value(&def).unwrap()})));
    assert_eq!((s, m.as_str()), (StatusCode::BAD_REQUEST, OFF));
    // Switched on by the owner: the file is listed and can be saved.
    runs.set_push(PushPolicy { enabled: true, ..Default::default() });
    assert!(runs.workflows().0.iter().any(|(d, _)| d.name == "ship"));
    assert!(runs.create(&json!({"definition": serde_json::to_value(&def).unwrap()})).is_ok());
    // The engine checks it at the start too (a re-run of an older run, a file read before): off again, refused again.
    runs.set_push(PushPolicy::default());
    let (_, m) = status(http::start(&runs.engine, &json!({"workflow": "other", "project": project.to_string_lossy(), "goal": "g"}), true).await);
    assert!(m.contains("which is off") || m.contains("no workflow"), "{m}");
}

fn waiting(project: &str) -> kagent_core::workflow::Run {
    let mut t = task("T1", &[], kagent_core::workflow::TaskState::Done);
    t.worktree = Some(TaskTree { n: 1, path: format!("{project}/.kagent/worktrees/run_abcd1234-t1"), branch: "kagent/run_abcd1234/t1".into(), base_branch: "main".into(), base_sha: "0".repeat(40), base_kind: "project".into(), also_depends: vec![] });
    let mut r = Round::new(1, String::new());
    r.commit = Some("1".repeat(40));
    t.rounds.push(r);
    let mut run = sample(project, RunState::Done, vec![t]);
    run.definition = kagent_core::workflow::Definition::parse(PUSHES, "ship", &|_, _| true).unwrap();
    run.pushes = vec![PushEntry { task: "T1".into(), n: 1, state: PushState::Asking, facts: None, fingerprint: "f".repeat(64), reason: String::new(), pushed: None, pushed_at: None, pull_request: None }];
    run
}

#[tokio::test]
async fn the_owners_route_answers_a_card_and_refuses_what_is_not_one() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().to_string_lossy().to_string();
    let (runs, _d) = rig_seeded(Arc::new(NoModel), &[waiting(&project)]).await;
    let e = &runs.engine;
    assert_eq!(status(push::answer(e, "run_abcd1234", "T1", &json!({"approve": true})).await).0, StatusCode::BAD_REQUEST);
    assert_eq!(status(push::answer(e, "run_abcd1234", "T1", &json!({"fingerprint": "x", "approve": true, "force": true})).await).0, StatusCode::BAD_REQUEST);
    assert_eq!(status(push::answer(e, "run_nope", "T1", &json!({"fingerprint": "x", "approve": true})).await).0, StatusCode::NOT_FOUND);
    assert_eq!(status(push::answer(e, "run_abcd1234", "T9", &json!({"fingerprint": "x", "approve": true})).await).0, StatusCode::CONFLICT);
    // Off by default: the card stays and says so.
    let (s, m) = status(push::answer(e, "run_abcd1234", "T1", &json!({"fingerprint": "f".repeat(64), "approve": true})).await);
    assert_eq!((s, m.as_str()), (StatusCode::CONFLICT, "pushing is off: switch it on in Settings -> Workflows -> Push"));
    assert_eq!(e.get("run_abcd1234").unwrap().pushes[0].state, PushState::Asking);
    // On: the facts are read again first; a folder that is no repository refuses it, and nothing is pushed.
    runs.set_push(PushPolicy { enabled: true, ..Default::default() });
    let run = push::answer(e, "run_abcd1234", "T1", &json!({"fingerprint": "f".repeat(64), "approve": true})).await.unwrap();
    assert_eq!(run.pushes[0].state, PushState::Refused, "{:?}", run.pushes[0]);
    // No is final.
    let run = push::answer(e, "run_abcd1234", "T1", &json!({"fingerprint": "", "approve": false})).await.unwrap();
    assert_eq!(run.pushes[0].state, PushState::Denied);
    assert_eq!(status(push::answer(e, "run_abcd1234", "T1", &json!({"fingerprint": "", "approve": true})).await).0, StatusCode::CONFLICT);
    assert_eq!(http::run_json(&run)["pushes"][0]["state"], "denied");
}

#[tokio::test]
async fn without_a_forge_a_pull_request_is_the_owners_command_and_no_is_kept() {
    use kagent_core::workflow::forge::{PullEntry, PullRequest, PullState};
    let dir = tempfile::tempdir().unwrap();
    let mut run = waiting(&dir.path().to_string_lossy());
    let request = PullRequest { base: "main".into(), head: "kagent/run_abcd1234/t1".into(), title: "t".into(), body: "b".into() };
    run.pushes[0].state = PushState::Pushed;
    run.pushes[0].pull_request = Some(PullEntry { state: PullState::NoForge, request, fingerprint: "p".into(), number: None, url: None, reason: String::new() });
    let (runs, _d) = rig_seeded(Arc::new(NoModel), &[run]).await;
    let e = &runs.engine;
    let (s, m) = status(push::answer_pull(e, "run_abcd1234", "T1", &json!({"fingerprint": "p", "approve": true})).await);
    assert_eq!((s, m.as_str()), (StatusCode::CONFLICT, "no forge is set up: open it yourself: gh pr create --base 'main' --head 'kagent/run_abcd1234/t1'"));
    assert_eq!(status(push::answer_pull(e, "run_nope", "T1", &json!({"fingerprint": "p", "approve": true})).await).0, StatusCode::NOT_FOUND);
    let run = push::answer_pull(e, "run_abcd1234", "T1", &json!({"fingerprint": "", "approve": false})).await.unwrap();
    assert_eq!(run.pushes[0].pull_request.as_ref().unwrap().state, PullState::Denied);
}

/// Security review 4: while another run of the same project works, a push waits (it could change the repository's config meanwhile).
#[tokio::test]
async fn a_push_waits_while_another_run_of_the_project_works() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().to_string_lossy().to_string();
    let mut mine = waiting(&p);
    mine.id = "run_beef0004".into();
    let mut other = sample(&p, RunState::Paused, vec![]);
    other.id = "run_beef0005".into();
    // Waiting for the owner's plan approval: active, and kept so by a restart (a working run comes back paused).
    other.state = RunState::AwaitingApproval;
    let (runs, _d) = rig_seeded(Arc::new(NoModel), &[mine, other]).await;
    runs.set_push(PushPolicy { enabled: true, ..Default::default() });
    let (s, m) = status(push::answer(&runs.engine, "run_beef0004", "T1", &json!({"fingerprint": "f".repeat(64), "approve": true})).await);
    assert_eq!((s, m.as_str()), (StatusCode::CONFLICT, "another run is working in this project: answer when it ended"));
}

/// Security review 3: while a push card waits for the owner's click, KAgent's own-window guard holds `push:<run>:<task>` (a model's input
/// that cannot be placed is refused, `tools/input_tests.rs`); the answer removes it, read from the run's state.
#[tokio::test]
async fn a_waiting_push_card_guards_kagents_window_until_it_is_answered() {
    use kagent_core::platform::own_window::standing;
    let dir = tempfile::tempdir().unwrap();
    let mut run = waiting(&dir.path().to_string_lossy());
    run.id = "run_beef0006".into();
    run.pushes[0].facts = Some(kagent_core::workflow::push::Facts { remote: "origin".into(), host: "github.com".into(), path: "o/r.git".into(), branch: "kagent/run_beef0006/t1".into(), sha: "1".repeat(40), previous: None, commits: vec![], commit_count: 1, files: 1, url_hash: "h".into() });
    let (runs, _d) = rig_seeded(Arc::new(NoModel), &[run]).await;
    assert!(standing().contains(&"push:run_beef0006:T1".to_string()), "{:?}", standing());
    let after = push::answer(&runs.engine, "run_beef0006", "T1", &json!({"fingerprint": "", "approve": false})).await.unwrap();
    assert_eq!(after.pushes[0].state, PushState::Denied);
    assert!(!standing().iter().any(|s| s.contains("run_beef0006")), "{:?}", standing());
    drop(runs);
}
