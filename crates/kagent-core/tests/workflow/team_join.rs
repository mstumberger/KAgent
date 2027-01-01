//! A team's run (workflows.md sections 26.4 to 26.7) in temporary repositories: two fake coders and one scripted model build three tasks
//! in three worktrees, each reviewed by a member of another tool, joined into the run's branch in dependency order, and the owner's branch
//! and checkout untouched; a conflict back once and then to the owner; a parked member; the owner's Reassign; a restart mid-join.

use std::path::Path;
use std::sync::Arc;

use kagent_core::workflow::{Decision, RunState, TaskState};
use serde_json::json;
use tokio::sync::Notify;

use super::rig::*;
use super::team_rig::*;
use super::worktree::{git, gitify};

const GOAL: &str = "build three things";

/// Everything of the owner's checkout that a run must not change: refs other than KAgent's, HEAD, the index, the status, the files.
fn owner_state(project: &Path) -> String {
    let refs: Vec<String> = git(project, &["for-each-ref", "--format=%(refname) %(objectname)"]).lines().filter(|l| !l.starts_with("refs/heads/kagent/")).map(str::to_string).collect();
    let index = std::fs::read(project.join(".git/index")).unwrap();
    let mut files: Vec<String> = Vec::new();
    for e in std::fs::read_dir(project).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name != ".git" && name != ".kagent" {
            files.push(format!("{name}={:?}", std::fs::read(e.path()).ok()));
        }
    }
    files.sort();
    format!("{refs:?}\nHEAD {} {}\nindex {}\nstatus [{}]\n{files:?}", git(project, &["symbolic-ref", "HEAD"]), git(project, &["rev-parse", "HEAD"]), index.len() as u64 * 31 + index.iter().map(|b| *b as u64).sum::<u64>(), git(project, &["status", "--porcelain"]))
}

fn is_ancestor(project: &Path, a: &str, b: &str) -> bool {
    std::process::Command::new("git").arg("-C").arg(project).args(["merge-base", "--is-ancestor", a, b]).status().unwrap().success()
}

#[tokio::test]
async fn two_coders_and_a_model_build_three_tasks_each_reviewed_by_another_member_and_joined_in_order() {
    if crate::needs_git::older_than(2, 38) {
        return;
    }
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}{LOCAL}"), 3).await;
    gitify(&w);
    let before = owner_state(&w.project);
    fake.act("claude-plan", Act::Say(team_plan(&[("T1", &[], "a.txt", json!("claude")), ("T2", &[], "b.txt", json!("codex")), ("T3", &["T1"], "c.txt", json!("local"))])));
    fake.act("claude-edit", Act::Write(vec![("a.txt", "a by claude\n".into())], REPORT));
    fake.act("codex-edit", Act::Write(vec![("b.txt", "b by codex\n".into())], REPORT));
    fake.act("codex-plan", Act::Say(pass_text()));
    fake.act("claude-plan", Act::Say(pass_text()));
    fake.act("claude-plan", Act::Say(pass_text()));
    let release = Arc::new(Notify::new());
    w.model.script("Implement T3: Title T3", vec![gate(&release, REPORT)]);
    let id = w.start("crew", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    // The local model writes in its worktree (the scripted model's tools write nothing): T3 started only after T1 was joined.
    until(10, "T3 is asked", || w.model.of("Implement T3: Title T3").len() == 1).await;
    let t1 = w.task(&id, "T1");
    assert!(t1.state == TaskState::Done && t1.team.as_ref().unwrap().join.is_some(), "T1 is in before T3 starts");
    let t3_tree = w.task(&id, "T3").worktree.unwrap();
    assert_eq!(t3_tree.base_branch, t1.worktree.as_ref().unwrap().branch, "T3 starts from T1's branch");
    std::fs::write(Path::new(&t3_tree.path).join("c.txt"), "c by local\n").unwrap();
    release.notify_one();
    let run = w.until_state(&id, RunState::Done).await;

    // Three worktrees and branches, each task written by its member and reviewed by a member of another tool.
    let trees: Vec<String> = run.tasks.iter().map(|t| t.worktree.as_ref().unwrap().path.clone()).collect();
    assert_eq!(trees.len(), 3);
    assert!(trees[0] != trees[1] && trees[1] != trees[2] && trees[0] != trees[2]);
    let who: Vec<(String, String)> = run.tasks.iter().map(|t| (t.team.as_ref().unwrap().assignee.clone(), t.team.as_ref().unwrap().reviews[0].member.clone())).collect();
    assert_eq!(who, [("claude".to_string(), "codex".to_string()), ("codex".into(), "claude".into()), ("local".into(), "claude".into())]);
    assert_eq!(fake.jobs_of("codex-plan")[0].project, Path::new(&trees[0]), "codex reviewed T1 in T1's worktree");
    assert!(w.model.of("Review T3: Title T3").is_empty(), "the local model wrote T3, so it did not review it");
    // Joined in dependency order: T1 before T3; every task tip is in the run's branch, which holds the three files.
    let joined = run.joined.clone().unwrap();
    let order: Vec<&str> = joined.tasks.iter().map(|t| t.task.as_str()).collect();
    assert!(order.iter().position(|t| *t == "T1") < order.iter().position(|t| *t == "T3"), "{order:?}");
    assert_eq!(joined.branch, format!("kagent/{id}/joined"));
    assert_eq!(git(&w.project, &["rev-parse", &format!("refs/heads/{}", joined.branch)]), joined.tip);
    for t in &run.tasks {
        assert!(is_ancestor(&w.project, &t.team.as_ref().unwrap().join.as_ref().unwrap().task_tip, &joined.tip), "{}", t.id);
    }
    for (file, text) in [("a.txt", "a by claude"), ("b.txt", "b by codex"), ("c.txt", "c by local")] {
        assert_eq!(git(&w.project, &["show", &format!("{}:{file}", joined.tip)]), text);
    }
    let merge = git(&w.project, &["log", "-1", "--format=%s %P", &joined.tip]);
    assert!(merge.starts_with(&format!("KAgent: run {id} joins t")), "{merge}");
    assert!(run.report.contains("Joined branch (KAgent never pushes or merges into your branches)") && run.report.contains("written by codex, reviewed by claude (round 1); joined"), "{}", run.report);
    // The owner's branch, HEAD, index, status and files: byte for byte the same.
    assert_eq!(owner_state(&w.project), before);
}

#[tokio::test]
async fn a_join_that_conflicts_goes_back_to_its_writer_once_and_the_second_try_is_joined() {
    if crate::needs_git::older_than(2, 38) {
        return;
    }
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}"), 1).await;
    gitify(&w);
    fake.act("claude-plan", Act::Say(team_plan(&[("T1", &[], "README.md", json!("claude")), ("T2", &[], "README.md", json!("codex"))])));
    fake.act("claude-edit", Act::Write(vec![("README.md", "one\n".into())], REPORT));
    fake.act("codex-plan", Act::Say(pass_text()));
    fake.act("codex-edit", Act::Write(vec![("README.md", "two\n".into())], REPORT));
    fake.act("claude-plan", Act::Say(pass_text()));
    // The writer takes the run's version and makes its change on top of it.
    fake.act("codex-edit", Act::Write(vec![("README.md", "one\n".into())], "Result: made the file on top of the joined version\nf1: fixed - my change is now on top of the run's branch\nVerified: the file is there\nNot verified: nothing else\nOpen questions: none"));
    fake.act("claude-plan", Act::Say(pass_text()));
    let id = w.start("crew", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let t2 = run.task("T2").unwrap();
    assert_eq!(t2.team.as_ref().unwrap().join_conflicts, 1);
    assert_eq!(t2.team.as_ref().unwrap().join.as_ref().unwrap().how, "merge");
    let back = t2.rounds.iter().find(|r| r.report.contains("conflict")).unwrap();
    assert!(back.findings[0].what.contains("conflicts in README.md") && back.findings[0].why.contains("+one"), "{:?}", back.findings);
    // The second job of codex carried the conflict as a finding.
    let jobs = fake.jobs_of("codex-edit");
    assert!(jobs.len() == 2 && jobs[1].text.contains("conflicts in README.md"), "{}", jobs[1].text);
    assert_eq!(git(&w.project, &["show", &format!("{}:README.md", run.joined.unwrap().tip)]), "one");
}

#[tokio::test]
async fn a_second_conflict_goes_to_the_owner_who_accepts_it_unjoined() {
    if crate::needs_git::older_than(2, 38) {
        return;
    }
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}"), 1).await;
    gitify(&w);
    fake.act("claude-plan", Act::Say(team_plan(&[("T1", &[], "README.md", json!("claude")), ("T2", &[], "README.md", json!("codex"))])));
    fake.act("claude-edit", Act::Write(vec![("README.md", "one\n".into())], REPORT));
    fake.act("codex-plan", Act::Say(pass_text()));
    fake.act("codex-edit", Act::Write(vec![("README.md", "two\n".into())], REPORT));
    fake.act("claude-plan", Act::Say(pass_text()));
    fake.act("codex-edit", Act::Write(vec![("README.md", "three\n".into())], "Result: made the file on top of the joined version\nf1: fixed - my change is now on top of the run's branch\nVerified: the file is there\nNot verified: nothing else\nOpen questions: none"));
    fake.act("claude-plan", Act::Say(pass_text()));
    let id = w.start("crew", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let t2 = w.until_task(&id, "T2", TaskState::NeedsOwner).await;
    assert_eq!(t2.team.as_ref().unwrap().join_conflicts, 2);
    assert!(t2.error.contains("conflicts again"), "{}", t2.error);
    assert!(w.notices().iter().any(|n| n.contains("conflicts again")));
    let tip = w.run(&id).joined.unwrap().tip;
    w.engine.decide(&id, "T2", Decision::Accept).await.unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.joined.as_ref().unwrap().tip, tip, "nothing was forced into the run's branch");
    assert!(run.report.contains("- not joined: T2"), "{}", run.report);
}

#[tokio::test]
async fn a_parked_member_does_not_stop_the_others_and_a_reassigned_task_keeps_its_history() {
    if crate::needs_git::older_than(2, 38) {
        return;
    }
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}{LOCAL}"), 2).await;
    gitify(&w);
    fake.act("claude-plan", Act::Say(team_plan(&[("T1", &[], "a.txt", json!("claude")), ("T2", &[], "b.txt", json!("codex"))])));
    fake.act("claude-edit", Act::Fail("usage limit reached: resets 3pm"));
    fake.act("codex-edit", Act::Write(vec![("b.txt", "b\n".into())], REPORT));
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = w.start("crew", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let t1 = w.until_task(&id, "T1", TaskState::Parked).await;
    // The others go on: T2 is written, reviewed by local (claude waits for its limit), joined.
    let t2 = w.until_task(&id, "T2", TaskState::Done).await;
    assert_eq!(t2.team.as_ref().unwrap().reviews[0].member, "local");
    w.until_state(&id, RunState::Parked).await;
    // The engine never reassigns by itself; the owner does.
    assert_eq!(w.task(&id, "T1").team.unwrap().assignee, "claude");
    fake.act("codex-edit", Act::Write(vec![("a.txt", "a\n".into())], REPORT));
    fake.act("claude-plan", Act::Say(pass_text()));
    assert!(w.engine.reassign(&id, "T1", "ghost").await.unwrap_err().to_string().contains("one of the team"));
    assert!(w.engine.reassign(&id, "T1", "claude").await.unwrap_err().to_string().contains("claude's already"));
    w.engine.reassign(&id, "T1", "codex").await.unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    let team = t.team.as_ref().unwrap();
    assert_eq!((team.assignee.as_str(), team.reassigned.len(), team.reassigned[0].from.as_str(), team.reassigned[0].state.as_str()), ("codex", 1, "claude", "parked"));
    assert_eq!(t.worktree.as_ref().unwrap().path, t1.worktree.as_ref().unwrap().path, "the same worktree and branch");
    assert_eq!(t.attempts.len(), 2);
    assert_eq!(t.attempts[0].outcome.as_deref(), Some("reassigned"));
    assert!(t.attempts[1].worker.contains("codex-edit"), "{:?}", t.attempts[1]);
    assert_eq!(team.reviews.last().unwrap().member, "claude", "codex's work is reviewed by claude, whose limit no longer holds a task");
    assert!(team.join.is_some());
}

#[tokio::test]
async fn a_restart_in_the_middle_of_a_join_leaves_the_runs_branch_sound() {
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}"), 1).await;
    let base = gitify(&w);
    fake.act("claude-plan", Act::Say(team_plan(&[("T1", &[], "a.txt", json!("claude"))])));
    fake.act("claude-edit", Act::Write(vec![("a.txt", "a\n".into())], REPORT));
    fake.act("codex-plan", Act::Say(pass_text()));
    let id = w.start("crew", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let tip = run.joined.unwrap().tip;
    let branch = format!("refs/heads/kagent/{id}/joined");
    let file = w.dir.path().join(format!("runs/{id}/run.json"));
    // The daemon stopped after the ref moved and before the run recorded it (a), and before the ref moved at all (b).
    for moved in [true, false] {
        let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        v["state"] = json!("working");
        v["joined"] = serde_json::Value::Null;
        v["report"] = json!("");
        v["tasks"][0]["state"] = json!("joining");
        v["tasks"][0]["team"]["join"] = serde_json::Value::Null;
        std::fs::write(&file, serde_json::to_string(&v).unwrap()).unwrap();
        if !moved {
            git(&w.project, &["update-ref", "-d", &branch]);
        }
        let engine = super::restart::restarted(&w);
        assert_eq!(engine.get(&id).unwrap().state, RunState::Paused, "a joining task's run comes back paused");
        engine.continue_run(&id).await.unwrap();
        until(10, "the run ends again", || engine.get(&id).unwrap().state == RunState::Done).await;
        let again = engine.get(&id).unwrap();
        let how = again.tasks[0].team.as_ref().unwrap().join.as_ref().unwrap().how.clone();
        assert_eq!(how, if moved { "already" } else { "fast-forward" });
        assert_eq!(git(&w.project, &["rev-parse", &branch]), tip, "the same tip: no second commit");
        assert_eq!(git(&w.project, &["rev-list", "--count", &format!("{base}..{branch}")]), "1");
    }
}

#[tokio::test]
async fn a_repository_with_a_merge_driver_is_not_joined_and_the_owner_decides() {
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}"), 1).await;
    gitify(&w);
    // A merge driver is a program of the repository: KAgent will not run one, so it joins nothing (workflows.md section 26.5).
    let mark = w.dir.path().join("driver-ran");
    git(&w.project, &["config", "merge.evil.driver", &format!("touch {}", mark.display())]);
    fake.act("claude-plan", Act::Say(team_plan(&[("T1", &[], "a.txt", json!("claude"))])));
    fake.act("claude-edit", Act::Write(vec![("a.txt", "a\n".into())], REPORT));
    fake.act("codex-plan", Act::Say(pass_text()));
    let id = w.start("crew", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let t1 = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert!(t1.error.contains("configures a merge driver"), "{}", t1.error);
    assert!(!mark.exists(), "the driver did not run");
    let refs = git(&w.project, &["for-each-ref", "--format=%(refname)", &format!("refs/heads/kagent/{id}/joined")]);
    assert!(refs.is_empty(), "no run branch was made: {refs}");
    w.engine.stop_run(&id).await.unwrap();
}
