//! H10 (workflows.md section 22): one task tried by several workers. The scripted model is keyed by the task and the model (`<tag>@<model>`),
//! the coder is a fake, the repositories are temporary ones, and every wait is on an event (`until`), never on wall-clock time.

use std::sync::{Arc, Mutex};

use kagent_core::agent::project_rules::ProjectRules;
use kagent_core::workflow::budget::Limits;
use kagent_core::workflow::{CompareRequest, CompareState, EngineConfig, EngineError, Kind, RunState, TaskState, WorkerSpec};
use tokio::sync::Notify;

use super::coder::{coded, Play};
use super::rig::*;
use super::worktree::{git, gitify, REPORT};

pub const IMPL: &str = "Implement T1: build it";
pub const REVIEW: &str = "Review T1: build it";
pub const ALPHA: &str = "acme::alpha-9";
pub const BETA: &str = "zeta::beta-3";

pub fn sub(model: &str) -> WorkerSpec {
    WorkerSpec { kind: Kind::Subagent, profile: "implementer".into(), model: Some(model.into()) }
}

pub fn coder(profile: &str) -> WorkerSpec {
    WorkerSpec { kind: Kind::Coder, profile: profile.into(), model: None }
}

pub fn limit() -> Limits {
    Limits { requests: Some(40), ..Default::default() }
}

pub fn req(w: &Wf, workers: Vec<WorkerSpec>) -> CompareRequest {
    CompareRequest { workflow: "implement-review".into(), project: w.project.to_string_lossy().to_string(), goal: "build it".into(), budget: limit(), workers, attended: true }
}

/// A repository with one commit, the workers' folder.
pub async fn repo() -> Wf {
    let w = wf().await;
    gitify(&w);
    w
}

/// The run of a label.
pub fn run_of(w: &Wf, cid: &str, label: &str) -> kagent_core::workflow::Run {
    let id = w.engine.comparison(cid).unwrap().candidate(label).unwrap().run.clone().expect("the candidate has a run");
    w.run(&id)
}

/// The label that runs `model`.
pub fn label_of(w: &Wf, cid: &str, model: &str) -> String {
    w.engine.comparison(cid).unwrap().candidates.iter().find(|k| k.worker.model.as_deref() == Some(model)).unwrap().label.clone()
}

pub fn script_for(w: &Wf, model: &str, steps: Vec<Step>) {
    w.model.script(&format!("{IMPL}@{model}"), steps);
}

pub async fn until_comparison(w: &Wf, cid: &str, state: CompareState) {
    until_said(10, || format!("comparison {cid} is {:?}", w.engine.comparison(cid).map(|c| w.engine.comparison_state(&c))), || w.engine.comparison(cid).is_some_and(|c| w.engine.comparison_state(&c) == state)).await;
}

#[tokio::test]
async fn two_candidates_run_one_task_from_one_base_each_in_its_own_worktree_and_branch() {
    let w = repo().await;
    let base = git(&w.project, &["rev-parse", "HEAD"]);
    let (ra, rb) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    script_for(&w, ALPHA, vec![gate(&ra, REPORT)]);
    script_for(&w, BETA, vec![gate(&rb, REPORT)]);
    w.model.script(REVIEW, vec![pass(), pass()]);
    let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
    // The labels are A and B (their order is a shuffle), both candidates started, and the record is on disk.
    let mut labels: Vec<&str> = c.candidates.iter().map(|k| k.label.as_str()).collect();
    labels.sort();
    assert_eq!(labels, ["A", "B"]);
    assert!(c.candidates.iter().all(|k| k.run.is_some()), "{:?}", c.candidates);
    assert!(c.id.starts_with("cmp_") && w.dir.path().join(format!("comparisons/{}.json", c.id)).exists());
    until(10, "both implementers are running in their worktrees", || {
        c.candidates.iter().all(|k| w.run(k.run.as_ref().unwrap()).tasks.first().is_some_and(|t| t.worktree.is_some())) && w.model.of(IMPL).len() == 2
    })
    .await;
    let runs: Vec<_> = c.candidates.iter().map(|k| w.run(k.run.as_ref().unwrap())).collect();
    let trees: Vec<_> = runs.iter().map(|r| r.tasks[0].worktree.clone().unwrap()).collect();
    // One base for all: the project's HEAD when the comparison started.
    assert_eq!(c.base.sha, base);
    assert!(trees.iter().all(|t| t.base_sha == base && t.base_kind == "project"), "{trees:?}");
    assert!(runs.iter().all(|r| r.base.as_ref().map(|b| b.sha.as_str()) == Some(base.as_str())));
    // Separate worktrees and branches, each of its own run.
    assert_ne!(trees[0].path, trees[1].path);
    assert_ne!(trees[0].branch, trees[1].branch);
    for (k, r) in c.candidates.iter().zip(&runs) {
        assert_eq!(r.compare.as_ref().map(|t| (t.comparison.as_str(), t.label.as_str())), Some((c.id.as_str(), k.label.as_str())));
        // The candidate's definition: its own worker and model on the implementer step, a worktree, one task.
        let step = r.definition.step(kagent_core::workflow::Role::Implementer).unwrap();
        assert_eq!((step.model.clone(), step.isolation.as_deref(), step.hard.is_none()), (k.worker.model.clone(), Some("worktree"), true));
        assert_eq!(r.definition.budget.task.requests, Some(40), "the budget of each candidate");
        assert_eq!((r.tasks.len(), r.tasks[0].id.as_str()), (1, "T1"));
    }
    // Each worker works in its own folder; its model is the candidate's (the script of its model answered it).
    for (k, t) in c.candidates.iter().zip(&trees) {
        let session = w.session_of(k.run.as_ref().unwrap(), "T1", "implementer");
        assert_eq!(w.agent.project(&session).await.unwrap().as_deref(), Some(t.path.as_str()));
        std::fs::write(std::path::Path::new(&t.path).join(format!("{}.txt", k.label)), "x\n").unwrap();
    }
    ra.notify_one();
    rb.notify_one();
    until_comparison(&w, &c.id, CompareState::Done).await;
    assert!(c.candidates.iter().all(|k| w.run(k.run.as_ref().unwrap()).state == RunState::Done));
    // The project itself did not change.
    assert_eq!((git(&w.project, &["status", "--porcelain"]), git(&w.project, &["rev-parse", "HEAD"])), (String::new(), base));
}

#[tokio::test]
async fn a_comparison_that_cannot_be_made_is_refused_before_anything_is_made() {
    let w = repo().await;
    w.defs.lock().unwrap().insert("planned".into(), "name: planned\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {kind: subagent, profile: planner}\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n".into());
    let bad = |e: EngineError, needle: &str| assert!(matches!(&e, EngineError::Invalid(m) if m.contains(needle)), "{e}");
    // No limit in any unit: a comparison cannot run away.
    let mut r = req(&w, vec![sub(ALPHA), sub(BETA)]);
    r.budget = Limits::default();
    bad(w.engine.start_comparison(r).await.unwrap_err(), "needs a limit for each candidate in at least one unit");
    bad(w.engine.start_comparison(req(&w, vec![sub(ALPHA)])).await.unwrap_err(), "workers: 2 to 4, not 1");
    bad(w.engine.start_comparison(req(&w, ["a::1", "b::2", "c::3", "d::4", "e::5"].map(sub).to_vec())).await.unwrap_err(), "workers: 2 to 4, not 5");
    bad(w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(ALPHA)])).await.unwrap_err(), "the same worker twice");
    let mut r = req(&w, vec![sub(ALPHA), sub(BETA)]);
    r.workflow = "planned".into();
    bad(w.engine.start_comparison(r).await.unwrap_err(), "without a planner");
    let mut r = req(&w, vec![sub(ALPHA), sub(BETA)]);
    r.workflow = "review-only".into();
    bad(w.engine.start_comparison(r).await.unwrap_err(), "an implementer and a reviewer");
    // A coder with a model, an unknown profile, and a reviewer that is the same worker.
    bad(w.engine.start_comparison(req(&w, vec![WorkerSpec { kind: Kind::Coder, profile: "claude-edit".into(), model: Some("a::b".into()) }, sub(BETA)])).await.unwrap_err(), "workers[0]");
    bad(w.engine.start_comparison(req(&w, vec![WorkerSpec { kind: Kind::Subagent, profile: "no-such".into(), model: None }, sub(BETA)])).await.unwrap_err(), "no profile 'no-such'");
    let mut r = req(&w, vec![WorkerSpec { kind: Kind::Subagent, profile: "reviewer".into(), model: None }, sub(BETA)]);
    r.workflow = "implement-review".into();
    bad(w.engine.start_comparison(r).await.unwrap_err(), "same as the implementer");
    // Not a repository.
    let plain = tempfile::tempdir().unwrap();
    let mut r = req(&w, vec![sub(ALPHA), sub(BETA)]);
    r.project = plain.path().to_string_lossy().to_string();
    bad(w.engine.start_comparison(r).await.unwrap_err(), "not a git repository");
    // Nothing exists: no comparison, no run, no worktree, no request to a model.
    assert!(w.engine.list_comparisons(None).is_empty() && w.engine.list(None).is_empty());
    assert!(!w.dir.path().join("comparisons").exists() && !w.project.join(".kagent").exists());
    assert_eq!(w.model.requests(), 0);
}

#[tokio::test]
async fn a_limit_in_the_definition_is_enough_and_the_requests_limit_is_merged_over_it() {
    let w = repo().await;
    w.defs.lock().unwrap().insert("limited".into(), "name: limited\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\nbudget:\n  task: {requests: 9, tokens: 5000}\n".into());
    script_for(&w, ALPHA, vec![Step::Hold]);
    script_for(&w, BETA, vec![Step::Hold]);
    let mut r = req(&w, vec![sub(ALPHA), sub(BETA)]);
    (r.workflow, r.budget) = ("limited".into(), Limits { minutes: Some(30), ..Default::default() });
    let c = w.engine.start_comparison(r).await.unwrap();
    let t = run_of(&w, &c.id, "A").definition.budget.task;
    assert_eq!((t.requests, t.tokens, t.minutes), (Some(9), Some(5000), Some(30)), "unit by unit: the request's, else the definition's");
    w.engine.stop_comparison(&c.id).await.unwrap();
}

struct Rule {
    refused: Vec<String>,
}

impl ProjectRules for Rule {
    fn model(&self, _: &str, model_ref: &str) -> Option<String> {
        self.refused.iter().any(|m| m == model_ref).then(|| format!("not sent: project acme allows only local providers; {model_ref} is at Cloud"))
    }
    fn coder(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn restricts(&self, _: &str) -> Option<String> {
        Some("project acme allows only local providers".into())
    }
}

#[tokio::test]
async fn a_candidate_the_projects_rule_refuses_refuses_the_whole_comparison() {
    let w = repo().await;
    w.agent.set_project_rules(Arc::new(Rule { refused: vec![BETA.into()] }));
    let e = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap_err();
    assert!(matches!(&e, EngineError::Invalid(m) if m.starts_with("workers[1] (implementer (zeta::beta-3)): the implementer (implementer): not sent: project acme allows only local providers")), "{e}");
    assert!(w.engine.list_comparisons(None).is_empty() && w.engine.list(None).is_empty(), "nothing was made");
    assert_eq!(w.model.requests(), 0, "no request was made");
}

#[tokio::test]
async fn only_one_comparison_of_a_project_runs_at_a_time() {
    let w = repo().await;
    script_for(&w, ALPHA, vec![Step::Hold]);
    script_for(&w, BETA, vec![Step::Hold]);
    let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
    let e = w.engine.start_comparison(req(&w, vec![sub("c::1"), sub("d::2")])).await.unwrap_err();
    assert!(matches!(&e, EngineError::Conflict(m) if m == &format!("a comparison of this project is running ({}): stop it or wait for it", c.id)), "{e}");
    w.engine.stop_comparison(&c.id).await.unwrap();
    // A stopped one no longer blocks.
    until(10, "the held workers are gone", || w.engine.list(None).iter().all(|r| r.state.is_final())).await;
    script_for(&w, "c::1", vec![Step::Hold]);
    script_for(&w, "d::2", vec![Step::Hold]);
    let second = w.engine.start_comparison(req(&w, vec![sub("c::1"), sub("d::2")])).await.unwrap();
    assert_ne!(second.id, c.id);
    w.engine.stop_comparison(&second.id).await.unwrap();
}

#[tokio::test]
async fn stop_stops_every_candidate_and_a_queued_one_never_gets_a_run() {
    let w = repo().await;
    w.engine.set_config(EngineConfig { max_runs: 1, ..Default::default() });
    script_for(&w, ALPHA, vec![Step::Hold]);
    script_for(&w, BETA, vec![Step::Hold]);
    let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
    let states: Vec<_> = c.candidates.iter().map(|k| (k.label.as_str(), k.state)).collect();
    assert_eq!(states, [("A", kagent_core::workflow::compare::CandidateState::Started), ("B", kagent_core::workflow::compare::CandidateState::Queued)], "one slot: A runs, B waits");
    let first = c.candidates[0].run.clone().unwrap();
    until(10, "A asks its model", || w.model.of(IMPL).len() == 1).await;
    let stopped = w.engine.stop_comparison(&c.id).await.unwrap();
    assert!(stopped.stopped && stopped.candidates[1].run.is_none());
    assert_eq!(stopped.candidates[1].state, kagent_core::workflow::compare::CandidateState::Stopped);
    assert_eq!(w.run(&first).state, RunState::Stopped);
    assert_eq!(w.engine.comparison_state(&stopped), CompareState::Stopped);
    assert_eq!(w.engine.list(None).len(), 1, "B never had a run");
    assert!(matches!(w.engine.stop_comparison(&c.id).await, Err(EngineError::Conflict(_))), "it has ended already");
}

#[tokio::test]
async fn a_candidate_that_waits_for_a_slot_starts_when_a_run_lets_go_of_one() {
    let w = repo().await;
    w.engine.set_config(EngineConfig { max_runs: 1, ..Default::default() });
    let release = Arc::new(Notify::new());
    script_for(&w, ALPHA, vec![gate(&release, REPORT), say(REPORT)]);
    script_for(&w, BETA, vec![say(REPORT)]);
    w.model.script(REVIEW, vec![pass(), pass()]);
    let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
    let (first, second) = (&c.candidates[0], &c.candidates[1]);
    assert!(first.run.is_some() && second.run.is_none(), "the second waits");
    release.notify_one();
    // No timer and no click: the end of the first run starts the second, in label order.
    until_comparison(&w, &c.id, CompareState::Done).await;
    let c = w.engine.comparison(&c.id).unwrap();
    assert!(c.candidates.iter().all(|k| k.run.as_ref().is_some_and(|r| w.run(r).state == RunState::Done)), "{:?}", c.candidates);
    assert_eq!(c.candidates[0].label, "A");
}

#[tokio::test]
async fn a_parked_candidate_waits_while_the_other_goes_on() {
    let (w, fake) = coded().await;
    gitify(&w);
    fake.play(Play::Fail("usage limit reached: Claude AI usage limit reached|1764500000"));
    script_for(&w, ALPHA, vec![say(REPORT)]);
    w.model.script(REVIEW, vec![pass()]);
    let c = w.engine.start_comparison(req(&w, vec![coder("claude-edit"), sub(ALPHA)])).await.unwrap();
    let coder_label = c.candidates.iter().find(|k| k.worker.kind == Kind::Coder).unwrap().label.clone();
    let sub_label = c.candidates.iter().find(|k| k.worker.kind == Kind::Subagent).unwrap().label.clone();
    let parked = w.until_state(&run_of(&w, &c.id, &coder_label).id, RunState::Parked).await;
    assert_eq!(parked.tasks[0].state, TaskState::Parked);
    w.until_state(&run_of(&w, &c.id, &sub_label).id, RunState::Done).await;
    let c = w.engine.comparison(&c.id).unwrap();
    assert_eq!(w.engine.comparison_state(&c), CompareState::Running, "a parked candidate is not ended: the comparison still waits for it");
    // Stop stops the parked one too.
    w.engine.stop_comparison(&c.id).await.unwrap();
    assert_eq!(w.run(&parked.id).state, RunState::Stopped);
}

#[tokio::test]
async fn after_a_restart_the_queue_waits_for_continue() {
    let w = repo().await;
    w.engine.set_config(EngineConfig { max_runs: 1, ..Default::default() });
    script_for(&w, ALPHA, vec![Step::Hold]);
    let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
    until(10, "A asks its model", || w.model.of(IMPL).len() == 1).await;
    let second = super::restart::restarted(&w);
    let back = second.comparison(&c.id).expect("the record was read back");
    assert!(back.halted && back.reason.contains("daemon restarted"), "{back:?}");
    assert_eq!(second.get(&c.candidates[0].run.clone().unwrap()).unwrap().state, RunState::Paused);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(second.comparison(&c.id).unwrap().candidates[1].run.is_none(), "nothing starts by itself");
    let back = second.continue_comparison(&c.id).await.unwrap();
    assert!(!back.halted && back.candidates[1].run.is_some(), "Continue starts the queue: {back:?}");
}

#[tokio::test]
async fn an_ordinary_run_is_never_a_candidate() {
    let w = repo().await;
    let r = w.start("implement-review", "build it").await;
    assert!(r.compare.is_none() && w.engine.list_comparisons(None).is_empty());
    w.engine.stop_run(&r.id).await.unwrap();
}

#[tokio::test]
async fn the_labels_are_shuffled_and_the_mapping_is_stored() {
    // Over several comparisons both orders of two workers turn up: the label is not the order the owner typed.
    let w = repo().await;
    let mut seen = std::collections::BTreeSet::new();
    let order = Arc::new(Mutex::new(Vec::new()));
    for _ in 0..24 {
        script_for(&w, ALPHA, vec![Step::Hold]);
        script_for(&w, BETA, vec![Step::Hold]);
        let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
        seen.insert(c.candidates.iter().map(|k| k.worker.model.clone().unwrap()).collect::<Vec<_>>());
        order.lock().unwrap().push(c.id.clone());
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(w.dir.path().join(format!("comparisons/{}.json", c.id))).unwrap()).unwrap();
        assert_eq!(saved["candidates"][0]["label"], "A");
        assert!(saved["candidates"][0]["worker"]["profile"].is_string(), "the mapping is on the comparison");
        w.engine.stop_comparison(&c.id).await.unwrap();
        until(10, "the held workers end", || w.engine.list(None).iter().all(|r| r.state.is_final()) && w.running_workers(&w.engine.list(None)[0].id) == 0).await;
    }
    assert_eq!(seen.len(), 2, "both orders came up in 24 tries: {seen:?}");
}

#[tokio::test]
async fn unapproved_check_commands_ask_once_before_anything_starts_and_then_run_unchanged_for_every_candidate() {
    let w = super::checks::chk("  - name: unit\n    argv: [sh, ok.sh]\n", 3, false).await;
    gitify(&w);
    super::checks::script(&w.project, "ok.sh", "echo fine");
    git(&w.project, &["add", "ok.sh"]);
    git(&w.project, &["commit", "-q", "-m", "checks"]);
    let mut r = req(&w, vec![sub(ALPHA), sub(BETA)]);
    r.workflow = "chk".into();
    // Unattended: refused as a run is, with the sentence that says where to approve.
    let mut unattended = req(&w, vec![sub(ALPHA), sub(BETA)]);
    (unattended.workflow, unattended.attended) = ("chk".into(), false);
    assert!(matches!(w.engine.start_comparison(unattended).await, Err(EngineError::Conflict(m)) if m.contains("not approved for this project")));
    // Attended: the comparison waits, before any candidate, run, worktree or request.
    let c = w.engine.start_comparison(r).await.unwrap();
    assert_eq!((w.engine.comparison_state(&c), c.pending_checks.len()), (CompareState::AwaitingChecks, 1));
    assert!(c.candidates.iter().all(|k| k.run.is_none()) && w.engine.list(None).is_empty());
    assert!(!w.project.join(".kagent").exists() && w.model.requests() == 0);
    until(5, "the notice", || w.notices().iter().any(|n| n.contains("approve its check commands"))).await;
    // Only the exact set the card showed approves.
    assert!(matches!(w.engine.approve_compare_checks(&c.id, &["0".repeat(64)]).await, Err(EngineError::Conflict(m)) if m.contains("the commands changed")));
    assert!(w.engine.list(None).is_empty());
    for model in [ALPHA, BETA] {
        script_for(&w, model, vec![say(REPORT)]);
    }
    w.model.script(REVIEW, vec![pass(), pass()]);
    let hashes: Vec<String> = c.pending_checks.iter().map(|p| p.hash.clone()).collect();
    let c = w.engine.approve_compare_checks(&c.id, &hashes).await.unwrap();
    assert!(c.pending_checks.is_empty() && c.candidates.iter().all(|k| k.run.is_some()));
    until_comparison(&w, &c.id, CompareState::Done).await;
    // The same command, unchanged, ran in every candidate's worktree and passed; no run asked for an approval of its own.
    for k in &c.candidates {
        let run = w.run(k.run.as_ref().unwrap());
        let checks = &run.tasks[0].rounds[0].checks;
        assert_eq!((checks.len(), checks[0].outcome, checks[0].argv.clone()), (1, kagent_core::workflow::checks::CheckOutcome::Passed, vec!["sh".to_string(), "ok.sh".into()]));
        assert!(run.pending_checks.is_empty());
    }
    // Approved once for the project: the next comparison does not ask.
    let mut again = req(&w, vec![sub("c::1"), sub("d::2")]);
    again.workflow = "chk".into();
    let second = w.engine.start_comparison(again).await.unwrap();
    assert!(second.pending_checks.is_empty() && !second.awaiting_checks);
    w.engine.stop_comparison(&second.id).await.unwrap();
}
