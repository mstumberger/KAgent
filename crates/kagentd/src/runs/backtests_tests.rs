//! The routes of evaluation sets and backtests (workflows.md section 32.7): the bodies, and that the owner's routes are the only way in.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;

use super::tests::{rig_with, Hang};
use super::{backtests, evalsets};
use crate::server::HttpError;

fn refused(r: Result<impl std::fmt::Debug, HttpError>) -> (StatusCode, String) {
    let HttpError(status, _, message) = r.unwrap_err();
    (status, message)
}

#[tokio::test]
async fn the_routes_check_their_bodies_and_a_refusal_makes_nothing() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let e = &runs.engine;
    let r = refused(evalsets::create(e, &json!({"name": "a", "add": ["run_00000000"], "prompt": "x"})));
    assert!(r.0 == StatusCode::BAD_REQUEST && r.1.contains("unknown field `prompt`"), "{}", r.1);
    assert_eq!(refused(evalsets::create(e, &json!({"name": "a", "add": ["run_00000000"]}))).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(evalsets::revise(e, "nope", &json!({"add": ["run_00000000"]}))).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(evalsets::view(e, "nope").await).0, StatusCode::NOT_FOUND);
    assert_eq!(evalsets::list(e).unwrap(), json!({"sets": []}));
    assert_eq!(refused(evalsets::delete(e, "nope").await).0, StatusCode::NOT_FOUND);
    let body = |budget: serde_json::Value| json!({"set": "a", "variant": {"models": {"implementer": "fake::m"}}, "budget": budget});
    let r = refused(backtests::start(e, &body(json!({}))).await);
    assert!(r.0 == StatusCode::BAD_REQUEST && r.1.contains("needs a budget"), "{}", r.1);
    assert_eq!(refused(backtests::start(e, &body(json!({"requests": 5}))).await).0, StatusCode::NOT_FOUND, "no such set");
    let mut with_planner = body(json!({"requests": 5}));
    with_planner["variant"] = json!({"models": {"planner": "fake::m"}});
    let r = refused(backtests::start(e, &with_planner).await);
    assert!(r.0 == StatusCode::BAD_REQUEST && r.1.contains("cannot change the planner"), "{}", r.1);
    let mut extra = body(json!({"requests": 5}));
    extra["prompt"] = json!("inline text");
    assert!(refused(backtests::start(e, &extra).await).1.contains("unknown field `prompt`"));
    assert_eq!(refused(backtests::view(e, "bt_nope")).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(e.stop_backtest("bt_00000000").await.map_err(HttpError::from)).0, StatusCode::NOT_FOUND);
    assert!(e.list_backtests().is_empty() && e.list(None).is_empty());
    assert!(!dir.path().join("evalsets").exists() && !dir.path().join("backtests").exists(), "nothing was written");
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for path in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        if path.is_dir() {
            if name != "tests" {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") && !name.starts_with("test") {
            out.push(path);
        }
    }
}

/// No tool, agent route, schedule, trigger or bot command starts, continues, stops or approves a backtest, or makes a set: the only callers
/// in the whole daemon and the tools of the core are these two route files.
#[test]
fn only_the_owners_routes_call_what_starts_a_backtest_or_makes_a_set() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    rust_files(&root.join("kagentd/src"), &mut files);
    rust_files(&root.join("kagent-core/src/tools"), &mut files);
    rust_files(&root.join("kagent-core/src/agent"), &mut files);
    let calls = [".start_backtest(", ".continue_backtest(", ".stop_backtest(", ".approve_backtest_checks(", ".create_set(", ".revise_set(", ".delete_set(", ".replay("];
    let callers: std::collections::BTreeSet<String> = files.iter().filter(|f| std::fs::read_to_string(f).is_ok_and(|t| calls.iter().any(|c| t.contains(c)))).map(|f| f.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert_eq!(callers.into_iter().collect::<Vec<_>>(), ["backtests.rs", "evalsets.rs"]);
}

#[tokio::test]
async fn no_ticket_is_made_for_a_replay() {
    use kagent_core::workflow::RunState;
    let (r, _engine) = crate::tickets::desk::tests_go::build_rig_engine().await;
    let project = r.project.to_string_lossy().to_string();
    let plain = super::tests::sample(&project, RunState::Done, vec![]);
    let mut replay = super::tests::sample(&project, RunState::Done, vec![]);
    replay.id = "run_beef0001".into();
    replay.backtest = Some(serde_json::from_value(json!({"id": "bt_00000001", "source": "run_abcd1234"})).unwrap());
    let (runs, _dir) = super::tests::rig_seeded(Arc::new(super::tests::Hang), &[plain.clone(), replay.clone()]).await;
    let (events, rx) = tokio::sync::broadcast::channel(8);
    super::tickets::TicketSync::new(r.tickets.clone(), runs.engine.clone()).spawn(rx);
    for _ in 0..200 {
        if runs.engine.get(&plain.id).unwrap().ticket.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(runs.engine.get(&plain.id).unwrap().ticket.is_some(), "the sync ran");
    assert_eq!(runs.engine.get(&replay.id).unwrap().ticket, None);
    drop(events);
}
