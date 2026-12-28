//! A replay and a backtest (workflows.md section 32): temporary repositories, the scripted model, a fake figure of free space.

use std::path::Path;
use std::sync::Arc;

use kagent_core::workflow::backtest::{RoleNames, Variant};
use kagent_core::workflow::budget::Limits;
use kagent_core::workflow::evalset::SetRun;
use kagent_core::workflow::{Engine, Kind, Run, RunState};
use tokio::sync::Notify;

use super::evalset::{finished, repo};
use super::rig::*;
use super::worktree::{git, REPORT};

pub const OTHER: &str = "ollama::other-model";

pub fn roles(implementer: Option<&str>, reviewer: Option<&str>) -> RoleNames {
    RoleNames { implementer: implementer.map(Into::into), reviewer: reviewer.map(Into::into), planner: None }
}

/// Another model for the implementer.
pub fn other_model() -> Variant {
    Variant { models: roles(Some(OTHER), None), ..Default::default() }
}

pub fn budget() -> Limits {
    Limits { requests: Some(40), ..Default::default() }
}

/// Scripts the workers of one replay of a `finished` run (no planner runs).
pub fn script_replay(w: &Wf, step: Step) {
    w.model.script("Implement T1: Title T1", vec![step]);
    w.model.script("Review T1: Title T1", vec![pass()]);
}

async fn replayed(w: &Wf, row: &SetRun, variant: &Variant) -> Run {
    let run = w.engine.replay(row, variant, &budget(), "bt_0000000a", true).await.unwrap();
    w.until_state(&run.id, RunState::Done).await
}

fn newer_commit(w: &Wf) -> String {
    std::fs::write(w.project.join("later.txt"), "later\n").unwrap();
    git(&w.project, &["add", "later.txt"]);
    git(&w.project, &["commit", "-q", "-m", "later"]);
    git(&w.project, &["rev-parse", "HEAD"])
}

#[tokio::test]
async fn a_replay_starts_from_the_recorded_base_not_from_head() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let head = newer_commit(&w);
    assert_ne!(head, row.base);
    script_replay(&w, say(REPORT));
    let run = replayed(&w, &row, &other_model()).await;
    let tree = run.tasks[0].worktree.clone().expect("a worktree");
    assert_eq!((run.base.as_ref().map(|b| b.sha.clone()), tree.base_sha.clone()), (Some(row.base.clone()), row.base.clone()));
    assert_eq!(git(Path::new(&tree.path), &["rev-parse", "HEAD"]), row.base, "the worktree is of the recorded commit");
    assert!(!Path::new(&tree.path).join("later.txt").exists());
}

#[tokio::test]
async fn a_replay_uses_the_recorded_plan_and_runs_no_planner() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let planners = w.model.of("Plan: one").len();
    script_replay(&w, say(REPORT));
    let run = replayed(&w, &row, &other_model()).await;
    let old = w.run(&source);
    assert_eq!(w.model.of("Plan: one").len(), planners, "no planner ran");
    assert_eq!(run.planner_session, None);
    let tasks = |r: &Run| r.tasks.iter().map(|t| (t.id.clone(), t.title.clone(), t.description.clone(), t.done_when.clone(), t.class)).collect::<Vec<_>>();
    assert_eq!(tasks(&run), tasks(&old));
    assert_eq!((run.plan_summary.as_str(), run.goal.as_str(), run.protected.clone()), ("the summary", "one", old.protected.clone()));
    let tag = run.backtest.clone().expect("tagged");
    assert_eq!((tag.id.as_str(), tag.source), ("bt_0000000a", source));
    assert_eq!(run.definition.budget.run, budget().or(old.definition.budget.run), "the backtest's budget holds for the replay");
    assert!(run.origin_session.is_none() && run.ticket.is_none() && run.schedule.is_none() && !run.desk);
}

#[tokio::test]
async fn the_variant_changes_only_the_named_role() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let before = w.model.of("Implement T1: Title T1").len();
    let reviewers = w.model.of("Review T1: Title T1").len();
    let was = w.model.of("Review T1: Title T1")[0].model.clone();
    script_replay(&w, say(REPORT));
    let run = replayed(&w, &row, &other_model()).await;
    assert_eq!(w.model.of("Implement T1: Title T1")[before].model, OTHER);
    assert_eq!(w.model.of("Review T1: Title T1")[reviewers].model, was, "the reviewer is as recorded");
    let (new, old) = (run.pins.clone().unwrap(), w.run(&source).pins.unwrap());
    let model = |p: &kagent_core::workflow::pins::Pins, who: &str| p.models.iter().find(|m| m.who == who).map(|m| m.model.clone());
    assert_eq!(model(&new, "implementer").as_deref(), Some(OTHER));
    for who in ["planner", "reviewer"] {
        assert_eq!(model(&new, who), model(&old, who), "{who}");
    }
    assert_eq!(new.profiles, old.profiles);
    // A profile variant changes that role's worker only.
    script_replay(&w, say(REPORT));
    let run = replayed(&w, &row, &Variant { profiles: roles(Some("custom-b"), None), ..Default::default() }).await;
    assert_eq!(w.model.of("Implement T1: Title T1").last().unwrap().model, "ownprov::custom-b-own");
    let worker = |r: &Run, step: &str| r.definition.steps.iter().find(|s| s.id == step).unwrap().worker.clone().unwrap().profile;
    assert_eq!((worker(&run, "build").as_str(), worker(&run, "review").as_str()), ("custom-b", "reviewer"));
}

#[tokio::test]
async fn a_planner_variant_is_refused() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let runs = w.engine.list(None).len();
    let try_it = |v: Variant| {
        let (engine, row) = (w.engine.clone(), row.clone());
        async move { engine.replay(&row, &v, &budget(), "bt_0000000a", true).await.unwrap_err().to_string() }
    };
    let planner = Variant { models: RoleNames { planner: Some(OTHER.into()), ..roles(Some(OTHER), None) }, ..Default::default() };
    assert!(try_it(planner).await.contains("cannot change the planner"));
    assert!(try_it(Variant::default()).await.contains("changes nothing"));
    assert!(try_it(Variant { profiles: roles(None, Some("nobody")), ..Default::default() }).await.contains("no profile 'nobody'"));
    assert_eq!(w.engine.list(None).len(), runs, "nothing started");
}

#[tokio::test]
async fn a_missing_base_commit_is_refused_and_starts_nothing() {
    let w = repo().await;
    let first = git(&w.project, &["rev-parse", "HEAD"]);
    newer_commit(&w);
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    assert_ne!(row.base, first);
    // The recorded commit is gone: the branches that held it are removed and the repository is pruned.
    for t in w.engine.cleanup_worktrees(&source).await.unwrap() {
        assert!(t.removed, "{t:?}");
    }
    git(&w.project, &["reset", "-q", "--hard", &first]);
    for branch in git(&w.project, &["for-each-ref", "--format=%(refname:short)", "refs/heads/kagent"]).lines() {
        git(&w.project, &["branch", "-q", "-D", branch]);
    }
    git(&w.project, &["reflog", "expire", "--expire=now", "--all"]);
    git(&w.project, &["gc", "-q", "--prune=now"]);
    let runs = w.engine.list(None).len();
    let why = w.engine.replay(&row, &other_model(), &budget(), "bt_0000000a", true).await.unwrap_err().to_string();
    assert_eq!(why, format!("the recorded base commit {} is not in the repository any more: it is not replayed from another one", row.base));
    assert_eq!(w.engine.list(None).len(), runs);
}

#[tokio::test]
async fn rerun_today_starts_from_head() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let head = newer_commit(&w);
    let hold = Arc::new(Notify::new());
    w.model.script("Plan: one", vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![gate(&hold, REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let run = w.engine.rerun(&source, true).await.unwrap();
    until(10, "the worktree", || w.run(&run.id).base.is_some()).await;
    assert_eq!(w.run(&run.id).base.unwrap().sha, head, "a re-run plans and works on today's code (28.2)");
    hold.notify_one();
    w.until_state(&run.id, RunState::Done).await;
}

/// The same daemon after the owner edited the `implementer` profile: another prompt and another model.
fn edited(w: &Wf) -> Arc<Engine> {
    let profiles = Arc::new(|name: &str| lookup_profile(name).map(|mut p| {
        if name == "implementer" {
            p.prompt = "THE EDITED PROMPT.".into();
            p.model = "ollama::edited-model".into();
        }
        p
    }));
    let engine = Engine::new(w.agent.clone(), w.dir.path().join("runs"), profiles, definitions(w.defs.clone()));
    engine.set_pin_key(PIN_KEY.to_vec());
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    engine.recover();
    engine
}

async fn ended(engine: &Arc<Engine>, id: &str) -> Run {
    until(10, "the replay ended", || engine.get(id).is_some_and(|r| r.state == RunState::Done)).await;
    engine.get(id).unwrap()
}

#[tokio::test]
async fn a_profile_the_variant_names_runs_as_it_is_today_also_when_the_source_used_it() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let engine = edited(&w);
    let variant = Variant { profiles: roles(Some("implementer"), None), ..Default::default() };
    script_replay(&w, say(REPORT));
    let run = engine.replay(&row, &variant, &budget(), "bt_0000000a", true).await.unwrap();
    let run = ended(&engine, &run.id).await;
    let seen = w.model.of("Implement T1: Title T1").pop().unwrap();
    assert!(seen.system.contains("THE EDITED PROMPT."), "{}", seen.system);
    assert_eq!(seen.model, "ollama::edited-model");
    let pin = run.pins.as_ref().unwrap().profile(Kind::Subagent, "implementer").unwrap();
    assert_eq!(pin.model, "ollama::edited-model", "the record says what ran");
    assert_eq!(run.pins.as_ref().unwrap().profile(Kind::Subagent, "reviewer"), w.run(&source).pins.unwrap().profile(Kind::Subagent, "reviewer"));
    // Without the variant naming it, the same profile stays the recorded one.
    script_replay(&w, say(REPORT));
    let run = engine.replay(&row, &other_model(), &budget(), "bt_0000000a", true).await.unwrap();
    ended(&engine, &run.id).await;
    assert!(!w.model.of("Implement T1: Title T1").pop().unwrap().system.contains("THE EDITED PROMPT."));
}

#[tokio::test]
async fn a_variant_profile_that_an_unchanged_role_uses_is_refused() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let runs = w.engine.list(None).len();
    for (variant, words) in [
        (Variant { profiles: roles(Some("reviewer"), None), ..Default::default() }, "the implementer the profile 'reviewer', which the reviewer of this run already uses"),
        (Variant { profiles: roles(None, Some("implementer")), models: roles(None, Some(OTHER)) }, "the reviewer the profile 'implementer', which the implementer of this run already uses"),
    ] {
        let why = w.engine.replay(&row, &variant, &budget(), "bt_0000000a", true).await.unwrap_err().to_string();
        assert!(why.contains(words), "{why}");
    }
    assert_eq!(w.engine.list(None).len(), runs, "nothing started");
}
