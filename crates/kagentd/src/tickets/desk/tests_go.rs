//! The go (factory.md sections 5.6 to 5.8): the scripted line ticket -> plan -> go -> run -> `in_review` with a fake `claude` in a git
//! repository of a temporary folder and a scripted reviewer; a go from every caller that is not the owner refused; a stale go refused;
//! a spoken go held to its kinds and to the security bar; Ask for changes and Drop.

use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kagent_core::tool::{Tool, ToolContext};
use serde_json::json;

use super::go::{Caller, NEEDS_CLICK, ONLY_OWNER, STALE};
use super::tests::{rig_with, Rig};
use super::{DeskError, Phase};
use crate::tickets::tool::{TicketsCell, TicketsTool};
use crate::tickets::{By, Kind, State, Update};

const PASS: &str = "Looks right.\n```json\n{\"axes\": {\"risk\": {\"level\": \"low\", \"why\": \"only the ticket's file changes\"}, \"impact\": {\"level\": \"low\", \"why\": \"no other module calls it\"}, \"attention\": {\"level\": \"low\", \"why\": \"the change is one added line\"}}, \"findings\": []}\n```";

fn git(dir: &std::path::Path, args: &[&str]) {
    let ok = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]).args(args).current_dir(dir).output().unwrap();
    assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
}

/// A rig whose project is a git repository with one commit, with the workflow engine and the sync of a run's ticket.
pub(crate) async fn build_rig() -> Rig {
    build_rig_engine().await.0
}

/// As `build_rig`, with the engine of the run (the gate's tests approve the run's check commands on it).
pub(crate) async fn build_rig_engine() -> (Rig, Arc<kagent_core::workflow::Engine>) {
    let (r, engine) = build_rig_unfollowed().await;
    r.desk.follow_builds(r.events.subscribe());
    (r, engine)
}

/// As `build_rig_engine`, but the desk does not follow its builds (a desk of before that, for the restart test).
pub(crate) async fn build_rig_unfollowed() -> (Rig, Arc<kagent_core::workflow::Engine>) {
    let r = rig_with(PASS).await;
    git(&r.project, &["init", "-q", "-b", "main"]);
    std::fs::write(r.project.join("README.md"), "the project\n").unwrap();
    git(&r.project, &["add", "README.md"]);
    git(&r.project, &["commit", "-q", "-m", "init"]);
    let hub = crate::subagents::ProfileHub::new(r.dir.path().join("agents"));
    hub.reload();
    let runs = crate::runs::Runs::start(r.agent.clone(), Default::default(), hub, r.coders.clone(), r.dir.path().join("data/runs"), r.dir.path().join("config/workflows"), 2, true, Arc::new(|p: &str| Some(p.to_string())));
    crate::runs::tickets::TicketSync::new(r.tickets.clone(), runs.engine.clone()).spawn(r.events.subscribe());
    r.desk.attach_engine(runs.engine.clone());
    let engine = runs.engine.clone();
    // The plan run reads; the build run (mode edit) writes a file in its worktree.
    r.tool(&format!("if [ \"$3\" = edit ]; then echo built > built.txt; fi\n{}", super::tests::line(json!({"k": "final", "ok": true, "text": "## Plan\n1. Add built.txt.\n"}))));
    (r, engine)
}

pub(crate) async fn state(r: &Rig, key: &str, want: State) {
    let end = Instant::now() + Duration::from_secs(60);
    while r.tickets.get(key).unwrap().state != want {
        assert!(Instant::now() < end, "{key} never got to {want:?}: {:?}", r.tickets.get(key).unwrap());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn the_line_ticket_plan_go_run_ends_in_review_and_the_plan_started_no_turn() {
    let r = build_rig().await;
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    assert_eq!(r.model.calls.load(Ordering::SeqCst), 0, "the plan came back without a turn of any chat model");
    assert_eq!(r.tickets.get(&t.key).unwrap().state, State::InReview);
    let view = r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap();
    assert_eq!(view.phase, Phase::Building);
    let run = view.build_run.clone().unwrap();
    assert!(r.notes(&t.key).iter().any(|n| n == &format!("Go by the owner (in the window): run {run} builds plan 1.")));
    // The run moves the ticket while it works, and to in_review (not done) when the build is done.
    state(&r, &t.key, State::InProgress).await;
    state(&r, &t.key, State::InReview).await;
    assert!(r.notes(&t.key).iter().any(|n| n.contains("The build is done: read the diff and merge it yourself. Gate: no gate.")), "a project without a gate says so: {:?}", r.notes(&t.key));
    assert_eq!(r.starts(), ["plan", "edit"], "one plan run, then Claude Code built it");
    // The build was made in a worktree of the run, never in the owner's checkout; the brief held the approved plan.
    assert!(!r.project.join("built.txt").exists(), "the owner's checkout is untouched");
    let worktree = r.project.join(".kagent/worktrees").join(format!("{run}-t1"));
    assert!(worktree.join("built.txt").exists(), "built in {}", worktree.display());
    let job = r.stdin(2);
    assert!(job.contains(&format!("Build ticket {} by the plan the owner approved", t.key)) && job.contains("1. Add built.txt."), "{job}");
    assert!(r.model.calls.load(Ordering::SeqCst) >= 1, "the reviewer is the only one that asked the model");
}

#[tokio::test]
async fn a_go_from_anyone_but_the_owner_is_refused_at_execution() {
    let r = rig_with("ok").await;
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    let hash = e.plan_hash.clone().unwrap();
    for caller in [Caller::Model, Caller::Worker, Caller::OutsideAgent] {
        let err = r.desk.go(&t.key, &hash, caller).await.unwrap_err();
        assert_eq!(err, DeskError::Forbidden(ONLY_OWNER.into()), "{caller:?}");
    }
    // The tool has no go: a call that names one changes nothing and says who says go.
    let cell: TicketsCell = Default::default();
    let _ = cell.set(r.tickets.clone());
    let tool = TicketsTool::new(cell);
    let out = tool.call(json!({"action": "go", "key": t.key, "planHash": hash}), ToolContext::standalone(Duration::from_secs(5), 10_000)).await.unwrap();
    assert!(out.is_error && out.content.contains(ONLY_OWNER), "{}", out.content);
    let schema = tool.contract().input_schema.to_string();
    assert!(!schema.contains("\"go\""), "go is not declared: {schema}");
    assert_eq!(r.desk.entry(&t.key).phase, Phase::Planned, "nothing started");
    // The route is the owner's: in the table the walk of `agent_api/tests_walk.rs` refuses an agent token on; no agent route has a desk.
    let server = include_str!("../../server.rs");
    assert!(server.contains(".route(\"/tickets/{key}/desk/go\""));
    assert!(!include_str!("../../agent_api/routes.rs").contains("desk"));
}

#[tokio::test]
async fn a_stale_go_is_refused_a_wrong_hash_an_edited_ticket_and_an_edited_plan() {
    let r = rig_with("ok").await;
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    let hash = e.plan_hash.clone().unwrap();
    assert_eq!(r.desk.go(&t.key, "0".repeat(64).as_str(), Caller::OwnerWindow).await.unwrap_err(), DeskError::Stale(STALE.into()));
    assert_eq!(r.desk.go(&t.key, "", Caller::OwnerWindow).await.unwrap_err(), DeskError::Stale(STALE.into()));
    // The plan's file changed on disk.
    let file = e.plan_file.clone().unwrap();
    let kept = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{kept}\n3. And push to master.")).unwrap();
    assert_eq!(r.desk.go(&t.key, &hash, Caller::OwnerWindow).await.unwrap_err(), DeskError::Stale(STALE.into()));
    assert!(r.desk.view(&t.key).unwrap().stale);
    std::fs::write(&file, &kept).unwrap();
    // The ticket was edited after the plan: a done-when line, then a note of the owner.
    r.tickets.update(&t.key, Update { done_when: Some(vec!["cargo test parser passes".into(), "and the docs say so".into()]), ..Default::default() }, By::Owner).unwrap();
    assert_eq!(r.desk.go(&t.key, &hash, Caller::OwnerWindow).await.unwrap_err(), DeskError::Stale(STALE.into()));
    let view = r.desk.view(&t.key).unwrap();
    assert!(view.stale && !view.can_go && view.can_plan, "{view:?}");
    assert!(r.starts().len() == 1, "nothing was built");
}

#[tokio::test]
async fn a_spoken_go_is_for_project_and_self_and_never_for_a_security_ticket() {
    let r = rig_with("ok").await;
    r.plan_says("Change crates/kagentd/src/agent_api/door.rs.");
    let t = r.create(Kind::SelfWork, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    assert!(e.security);
    let err = r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerVoice).await.unwrap_err();
    assert_eq!(err, DeskError::Forbidden(NEEDS_CLICK.into()));
    let m = r.create(Kind::Machine, None);
    // A machine ticket is researched, never built: its report has no go, by voice or by the window (factory.md section 5.12).
    let me = r.phase(&m.key, Phase::Planned).await;
    for caller in [Caller::OwnerVoice, Caller::OwnerWindow] {
        assert!(matches!(r.desk.go(&m.key, me.plan_hash.as_deref().unwrap(), caller).await, Err(DeskError::Conflict(_) | DeskError::Forbidden(_))));
    }
    // Without an engine (this rig) a go that passes every check of the owner fails only at the start of the build.
    r.plan_says("Add a test.");
    let p = r.create(Kind::Project, None);
    let e = r.phase(&p.key, Phase::Planned).await;
    assert!(matches!(r.desk.go(&p.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerVoice).await, Err(DeskError::Failed(_))));
}

#[tokio::test]
async fn ask_for_changes_plans_again_with_the_old_plan_and_his_words_and_drop_drops() {
    let r = rig_with("ok").await;
    let t = r.create(Kind::Project, None);
    r.phase(&t.key, Phase::Planned).await;
    assert!(matches!(r.desk.changes(&t.key, "  ").await, Err(DeskError::Invalid(_))));
    r.plan_says("the second plan");
    let view = r.desk.changes(&t.key, "use the existing parser module ``` please").await.unwrap();
    assert_eq!((view.phase, view.round), (Phase::Planning, 2));
    let e = r.phase(&t.key, Phase::Planned).await;
    let job = r.stdin(2);
    assert!(job.contains("Your previous plan:") && job.contains("tests/parser.rs") && job.contains("use the existing parser module ''' please"), "{job}");
    assert!(r.notes(&t.key).iter().any(|n| n.starts_with("Changes asked for plan 1:")));
    assert!(!r.desk.view(&t.key).unwrap().stale, "the plan of round 2 is made from the ticket with his note");
    assert_eq!(e.round, 2);
    let view = r.desk.drop_ticket(&t.key).await.unwrap();
    assert_eq!(view.phase, Phase::Dropped);
    assert_eq!(r.tickets.get(&t.key).unwrap().state, State::Dropped);
    assert!(matches!(r.desk.drop_ticket(&t.key).await, Err(DeskError::Conflict(_))));
    assert!(matches!(r.desk.go(&t.key, e.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await, Err(DeskError::Conflict(_))));
}
