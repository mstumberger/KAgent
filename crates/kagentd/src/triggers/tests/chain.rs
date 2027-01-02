//! The chain limit through GitHub (triggers.md section 5): a run that a trigger started pushes with the owner's login, and the next reading
//! sees it. On the records of real runs and a fake `gh`.

use super::github::{pull, reply};
use super::*;
use crate::readiness::gh::fake::FakeGh;
use crate::runs::tests::{rig_seeded, sample, task, Hang};
use crate::triggers::source_github::Github;
use crate::triggers::start::{pushed_by, EngineStarter};
use kagent_core::workflow::event::RunTrigger;
use kagent_core::workflow::{Run, RunState, TaskState};
use serde_json::json;

/// A run that ended and pushed commit `c` to the branch of its task.
fn pushed(id: &str, depth: Option<u32>, c: char) -> Run {
    let mut run = sample("/p", RunState::Done, vec![task("T1", &[], TaskState::Done)]);
    run.id = id.into();
    run.trigger = depth.map(|depth| RunTrigger { id: "trg_other".into(), key: "k".into(), depth });
    let sha = c.to_string().repeat(40);
    let facts = json!({"remote": "origin", "host": "github.com", "path": "me/app", "branch": format!("kagent/{id}/t1"), "sha": sha, "commits": [], "commitCount": 1, "files": 1, "urlHash": "u"});
    run.pushes = vec![serde_json::from_value(json!({"task": "T1", "n": 1, "state": "pushed", "facts": facts, "pushed": sha})).unwrap()];
    run
}

#[test]
fn who_pushed_a_branch_is_read_from_the_runs() {
    let runs = [pushed("run_0000000a", None, 'a'), pushed("run_0000000b", Some(2), 'b'), pushed("run_0000000c", Some(1), 'b')];
    let sha = |c: char| c.to_string().repeat(40);
    let of = |branch: &str, c: char| pushed_by(&runs, |r| r.trigger.as_ref().map_or(0, |t| t.depth), "bot/", branch, &sha(c));
    assert_eq!(of("fix/parser", 'e'), Some(0), "nobody's");
    assert_eq!(of("kagent/run_0000000a/t1", 'e'), Some(0), "a run no trigger started, whatever was pushed on it since");
    assert_eq!(of("kagent/run_0000000b/t1", 'e'), Some(2));
    assert_eq!(of("fix/parser", 'b'), Some(2), "its commit on another branch, and the deepest of two");
    assert_eq!((of("kagent/run_0000000f/t1", 'e'), of("bot/run_0000000f/t1", 'e')), (None, None), "a run that is not here");
    assert_eq!(of("kagent/coder/x", 'e'), Some(0), "a coding agent of a conversation is no run");
}

#[tokio::test]
async fn the_chain_limit_holds_through_github() {
    let (runs, d) = rig_seeded(Arc::new(Hang), &[pushed("run_0000000a", Some(3), 'a'), pushed("run_0000000b", Some(1), 'b')]).await;
    let t = Arc::new(Triggers::new(&d.path().join("config/triggers.json"), &d.path().join("triggers"), Arc::new(EngineStarter(runs.clone())), Arc::new(Local::now), None, key()));
    let project = d.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.to_string_lossy().to_string();
    let id = run::on_source(&t, &runs, &project, github());
    let gh = FakeGh::new("");
    let api = Github::new(Arc::new(gh.runner()), t.calls.clone(), chrono::Utc::now());
    let now = chrono::Utc::now();
    let of = |n: u32, run: &str, head: char, more: serde_json::Value| {
        let mut p = pull(n, head, json!({"headRefName": format!("kagent/{run}/t1"), "createdAt": (now - Duration::days(1)).to_rfc3339(), "updatedAt": now.to_rfc3339()}));
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let read = async |pulls: &[serde_json::Value]| {
        gh.scene(&reply(pulls), "", 0);
        t.states.change(&id, |s| s.poll = None);
        t.poll(&api).await;
    };
    read(&[of(7, "run_0000000a", 'c', json!({})), of(8, "run_0000000b", 'd', json!({}))]).await;
    // The run of depth 3 pushed to its pull request, and somebody with write access reviewed it.
    let at = (chrono::Utc::now() + Duration::seconds(1)).to_rfc3339();
    let review = json!({"reviews": {"nodes": [{"id": "PRR_1", "submittedAt": at, "authorAssociation": "OWNER", "authorCanPushToRepository": true, "author": {"__typename": "User", "login": "me"}}]}});
    read(&[of(7, "run_0000000a", 'a', review), of(8, "run_0000000b", 'd', json!({}))]).await;
    assert_eq!(t.log.list(&id).iter().map(|d| d.decision).collect::<Vec<_>>(), [Word::ChainLimit, Word::ChainLimit]);
    assert!(runs.engine.list(None).iter().all(|r| r.trigger.as_ref().is_none_or(|t| t.id != id)));
    // What the run of depth 1 pushed starts one of depth 2.
    read(&[of(7, "run_0000000a", 'a', json!({})), of(8, "run_0000000b", 'b', json!({}))]).await;
    let made: Vec<Run> = runs.engine.list(None).into_iter().filter(|r| r.trigger.as_ref().is_some_and(|t| t.id == id)).collect();
    assert_eq!(made.iter().map(|r| r.trigger.as_ref().unwrap().depth).collect::<Vec<_>>(), [2], "{:?}", t.log.list(&id));
    runs.engine.stop_run(&made[0].id).await.unwrap();
}
