//! W5 part B (workflows.md section 13.6 to 13.9): a worktree and a branch per task in temporary repositories made here, the base of a
//! dependent task, a project that cannot have worktrees, hostile task text, the reviewer's diff, the stacked report and cleanup.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use kagent_core::workflow::{EngineConfig, RunState, StartRequest, TaskState};
use tokio::sync::Notify;

use super::coder::{FakeCoder, Play};
use super::rig::*;

pub const ISO: &str = "name: iso\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {kind: subagent, profile: planner}\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n    parallel: 2\n    isolation: worktree\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: wrap\n    role: orchestrator\n    do: summary\n";
pub const REPORT: &str = "Result: made the file\nVerified: cargo test passes, 12 tests\nNot verified: the UI\nOpen questions: none";

pub fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// The rig's project folder becomes a repository with one commit.
pub fn gitify(w: &Wf) -> String {
    for args in [vec!["init", "-q"], vec!["config", "user.email", "o@example.test"], vec!["config", "user.name", "Owner"]] {
        git(&w.project, &args);
    }
    std::fs::write(w.project.join("README.md"), "hello\n").unwrap();
    git(&w.project, &["add", "README.md"]);
    git(&w.project, &["commit", "-q", "-m", "first"]);
    git(&w.project, &["rev-parse", "HEAD"])
}

pub async fn iso() -> Wf {
    let w = wf().await;
    w.defs.lock().unwrap().insert("iso".into(), ISO.into());
    w
}

fn pass_all(w: &Wf, tasks: &[&str]) {
    for t in tasks {
        w.model.script(&format!("Review {t}: Title {t}"), vec![pass()]);
    }
}

#[tokio::test]
async fn parallel_tasks_work_in_their_own_worktrees_and_the_report_lists_the_branches_as_a_stack() {
    let w = iso().await;
    let base = gitify(&w);
    w.model.script("Plan: two things", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    let (r1, r2) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script("Implement T1: Title T1", vec![gate(&r1, REPORT)]);
    w.model.script("Implement T2: Title T2", vec![gate(&r2, REPORT)]);
    pass_all(&w, &["T1", "T2"]);
    let id = w.start("iso", "two things").await.id;
    until(10, "both worktrees", || w.run(&id).tasks.len() == 2 && w.run(&id).tasks.iter().all(|t| t.worktree.is_some()) && w.running_workers(&id) == 2 && ["T1", "T2"].iter().all(|t| w.model.of(&format!("Implement {t}: Title {t}")).len() == 1)).await;
    let run = w.run(&id);
    let (t1, t2) = (run.tasks[0].worktree.clone().unwrap(), run.tasks[1].worktree.clone().unwrap());
    let project = std::fs::canonicalize(&w.project).unwrap();
    assert_eq!((t1.branch.as_str(), t2.branch.as_str()), (format!("kagent/{id}/t1").as_str(), format!("kagent/{id}/t2").as_str()));
    assert_eq!(t1.path, project.join(format!(".kagent/worktrees/{id}-t1")).to_string_lossy());
    assert_eq!((t1.base_kind.as_str(), t1.base_sha.as_str(), t2.base_sha.as_str()), ("project", base.as_str(), base.as_str()), "the same commit for both");
    assert_eq!(run.base.as_ref().map(|b| (b.sha.as_str(), b.dirty)), Some((base.as_str(), false)));
    // Each worker's folder is its own worktree (the session's project), not the project.
    let sessions: Vec<String> = ["T1", "T2"].iter().map(|t| w.session_of(&id, t, "implementer")).collect();
    assert_eq!(w.agent.project(&sessions[0]).await.unwrap().as_deref(), Some(t1.path.as_str()));
    assert_eq!(w.agent.project(&sessions[1]).await.unwrap().as_deref(), Some(t2.path.as_str()));
    assert!(w.model.of("Implement T1: Title T1")[0].users[0].contains(&format!("you work in your own git worktree {}", t1.path)), "the brief names the folder");
    std::fs::write(Path::new(&t1.path).join("a.txt"), "one\n").unwrap();
    std::fs::write(Path::new(&t2.path).join("b.txt"), "two\n").unwrap();
    assert!(!Path::new(&t1.path).join("b.txt").exists());
    r1.notify_one();
    r2.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    // Reviewed against the base, committed work included.
    assert!(w.model.of("Review T1: Title T1")[0].users[0].contains("+++ b/a.txt"), "{:?}", w.model.of("Review T1: Title T1")[0].users);
    assert_eq!(w.agent.project(&w.session_of(&id, "T1", "reviewer")).await.unwrap().as_deref(), Some(t1.path.as_str()), "the reviewer reads the worktree");
    // The stack: order, base, commits, what the workers said they checked; the commands are printed, not run.
    assert_eq!(run.stack.len(), 2);
    let e = &run.stack[0];
    assert_eq!((e.order, e.task.as_str(), e.branch.as_str(), e.base_branch.as_str(), e.commit_count, e.worktree_state.as_str()), (1, "T1", t1.branch.as_str(), git(&project, &["rev-parse", "--abbrev-ref", "HEAD"]).as_str(), 1, "present"));
    assert_eq!((e.verified.as_str(), e.not_verified.as_str(), e.commits[0].subject.as_str()), ("cargo test passes, 12 tests", "the UI", format!("KAgent: run {id} task t1 round 1").as_str()));
    assert!(run.report.contains("Stack (merge in this order; KAgent never pushes or merges)") && run.report.contains(&format!("git push -u origin kagent/{id}/t1")) && run.report.contains("gh pr create --base"), "{}", run.report);
    assert!(run.report.contains("checks as reported by the worker: cargo test passes, 12 tests"));
    // The project itself: no change, no new commit, no branch merged, the worktrees' branches exist.
    assert_eq!((git(&project, &["status", "--porcelain"]), git(&project, &["rev-parse", "HEAD"])), (String::new(), base));
    assert!(git(&project, &["branch", "--list", "kagent/*"]).contains(&t2.branch));
    assert!(!project.join("a.txt").exists());
    // The message to the owner's conversation (here none) would fence it: the page reads `stack`, a model reads fenced text.
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(w.dir.path().join(format!("runs/{id}/run.json"))).unwrap()).unwrap();
    assert_eq!(saved["stack"][1]["task"], "T2");
}

#[tokio::test]
async fn a_dependent_task_starts_on_its_parents_branch_after_the_parent_committed() {
    let w = iso().await;
    gitify(&w);
    w.model.script("Plan: chain", vec![plan(&[("T1", &[], &[]), ("T2", &["T1"], &[]), ("T3", &["T1", "T2"], &[])])]);
    let r1 = Arc::new(Notify::new());
    w.model.script("Implement T1: Title T1", vec![gate(&r1, REPORT)]);
    w.model.script("Implement T2: Title T2", vec![say(REPORT)]);
    w.model.script("Implement T3: Title T3", vec![say(REPORT)]);
    pass_all(&w, &["T1", "T2", "T3"]);
    let id = w.start("iso", "chain").await.id;
    until(10, "T1's worktree", || w.run(&id).tasks.first().is_some_and(|t| t.worktree.is_some())).await;
    let t1 = w.run(&id).tasks[0].worktree.clone().unwrap();
    assert!(w.run(&id).tasks[1].worktree.is_none(), "T2 waits for T1");
    std::fs::write(Path::new(&t1.path).join("a.txt"), "from T1\n").unwrap();
    r1.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    let tip1 = git(Path::new(&run.project), &["rev-parse", &format!("refs/heads/{}", t1.branch)]);
    let (t2, t3) = (run.tasks[1].worktree.clone().unwrap(), run.tasks[2].worktree.clone().unwrap());
    assert_eq!((t2.base_kind.as_str(), t2.base_branch.as_str(), t2.base_sha.as_str()), ("task", t1.branch.as_str(), tip1.as_str()));
    assert_eq!(std::fs::read_to_string(Path::new(&t2.path).join("a.txt")).unwrap(), "from T1\n", "T1's commit is in T2's folder");
    // T3 depends on T1 and T2: T1's branch is its base (the first), and T2's work is said not to be in it.
    assert_eq!((t3.base_branch.as_str(), t3.also_depends.as_slice()), (t1.branch.as_str(), ["T2".to_string()].as_slice()));
    assert!(w.model.of("Implement T3: Title T3")[0].users[0].contains("also depends on T2, whose changes are NOT in your folder"));
    assert_eq!(run.stack.iter().map(|e| (e.order, e.task.as_str())).collect::<Vec<_>>(), [(1, "T1"), (2, "T2"), (3, "T3")]);
    assert_eq!(run.stack[2].also_depends, ["T2"]);
    assert!(run.report.contains("also depends on T2: not in this branch, merge them first"), "{}", run.report);
}

#[tokio::test]
async fn a_project_that_cannot_have_worktrees_refuses_the_run_and_one_with_changes_starts_without_them() {
    let w = iso().await;
    let req = |w: &Wf| StartRequest { workflow: "iso".into(), project: w.project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None };
    // Not a repository.
    let e = w.engine.start_run(req(&w)).await.unwrap_err().to_string();
    assert!(e.contains("isolation: worktree") && e.contains("not a git repository"), "{e}");
    // A repository with no commit.
    git(&w.project, &["init", "-q"]);
    let e = w.engine.start_run(req(&w)).await.unwrap_err().to_string();
    assert!(e.contains("no commit yet"), "{e}");
    assert!(w.engine.list(None).is_empty(), "no run was made");
    // A project with uncommitted changes: the run goes on, from the commit, and says so.
    let base = gitify(&w);
    std::fs::write(w.project.join("wip.txt"), "unfinished\n").unwrap();
    std::fs::write(w.project.join("README.md"), "edited\n").unwrap();
    w.model.script("Plan: g", vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say(REPORT)]);
    pass_all(&w, &["T1"]);
    let id = w.engine.start_run(req(&w)).await.unwrap().id;
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.base.as_ref().map(|b| (b.sha.as_str(), b.dirty)), Some((base.as_str(), true)));
    let tree = run.tasks[0].worktree.clone().unwrap();
    assert_eq!(std::fs::read_to_string(Path::new(&tree.path).join("README.md")).unwrap(), "hello\n", "the committed file, not the edit");
    assert!(!Path::new(&tree.path).join("wip.txt").exists());
    assert_eq!(std::fs::read_to_string(w.project.join("wip.txt")).unwrap(), "unfinished\n", "the owner's changes are where they were");
    assert!(w.notices().iter().any(|n| n.contains("uncommitted changes") && n.contains("without them")), "{:?}", w.notices());
    assert!(run.report.contains("the project had uncommitted changes: the tasks started without them"), "{}", run.report);
}

#[tokio::test]
async fn hostile_task_text_never_reaches_a_folder_a_branch_or_a_commit_subject() {
    let w = iso().await;
    gitify(&w);
    let hostile = "../../x ; touch pwned `id` -rf\nsecond line";
    let tasks = serde_json::json!({"summary": "s", "tasks": [
        {"id": "..", "title": hostile, "description": "d", "done_when": ["x"], "depends_on": [], "files": []},
        {"id": "-rf", "title": "--force", "description": "d", "done_when": ["x"], "depends_on": [], "files": []},
        {"id": "..-", "title": "$(touch pwned2)", "description": "d", "done_when": ["x"], "depends_on": [], "files": []}]});
    w.model.script("Plan: g", vec![say(&format!("```json\n{tasks}\n```"))]);
    let a = format!("Implement ..: {hostile}");
    w.model.script(&a, vec![say(REPORT)]);
    w.model.script("Implement -rf: --force", vec![say(REPORT)]);
    w.model.script("Implement ..-: $(touch pwned2)", vec![say(REPORT)]);
    w.model.script(&format!("Review ..: {hostile}"), vec![pass()]);
    w.model.script("Review -rf: --force", vec![pass()]);
    w.model.script("Review ..-: $(touch pwned2)", vec![pass()]);
    let id = w.start("iso", "g").await.id;
    until(10, "the plan", || w.run(&id).tasks.len() == 3 || w.run(&id).state == RunState::AwaitingApproval).await;
    // Write something in each worktree so each has a commit.
    for n in 1..=3 {
        until(10, "a worktree", || w.run(&id).tasks[n - 1].worktree.is_some()).await;
        let t = w.run(&id).tasks[n - 1].worktree.clone().unwrap();
        std::fs::write(Path::new(&t.path).join("f.txt"), "x").unwrap();
    }
    let run = w.until_state(&id, RunState::Done).await;
    let project = std::fs::canonicalize(&w.project).unwrap();
    for (i, t) in run.tasks.iter().enumerate() {
        let tree = t.worktree.as_ref().unwrap();
        assert_eq!(tree.path, project.join(format!(".kagent/worktrees/{id}-t{}", i + 1)).to_string_lossy(), "{:?}", t.id);
        assert_eq!(tree.branch, format!("kagent/{id}/t{}", i + 1));
    }
    let entries: Vec<_> = std::fs::read_dir(project.join(".kagent/worktrees")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(entries.len(), 3, "{entries:?}");
    assert!(!project.join("pwned").exists() && !project.join("pwned2").exists() && !project.parent().unwrap().join("x").exists());
    assert_eq!(git(&project, &["branch", "--list", "kagent/*"]).lines().count(), 3);
    for e in &run.stack {
        assert!(e.commits.iter().all(|c| c.subject.starts_with("KAgent: run run_") && !c.subject.contains("force") && !c.subject.contains("touch")), "{:?}", e.commits);
    }
}

#[tokio::test]
async fn cleanup_removes_what_nothing_would_lose_and_says_why_for_the_rest() {
    let w = iso().await;
    gitify(&w);
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    let (r1, r2) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script("Implement T1: Title T1", vec![gate(&r1, REPORT)]);
    w.model.script("Implement T2: Title T2", vec![gate(&r2, REPORT)]);
    pass_all(&w, &["T1", "T2"]);
    let id = w.start("iso", "two").await.id;
    until(10, "worktrees", || w.run(&id).tasks.len() == 2 && w.run(&id).tasks.iter().all(|t| t.worktree.is_some())).await;
    let run = w.run(&id);
    let (t1, t2) = (run.tasks[0].worktree.clone().unwrap(), run.tasks[1].worktree.clone().unwrap());
    // While tasks work nothing is removed.
    let rows = w.engine.cleanup_worktrees(&id).await.unwrap();
    assert!(rows.iter().all(|r| !r.removed && r.why.contains("only a finished task")), "{rows:?}");
    std::fs::write(Path::new(&t1.path).join("a.txt"), "one\n").unwrap();
    std::fs::write(Path::new(&t2.path).join("b.txt"), "two\n").unwrap();
    r1.notify_one();
    r2.notify_one();
    w.until_state(&id, RunState::Done).await;
    // A file the worker left after KAgent's commit makes T2's worktree unclean.
    std::fs::write(Path::new(&t2.path).join("late.txt"), "late\n").unwrap();
    let rows = w.engine.cleanup_worktrees(&id).await.unwrap();
    assert_eq!((rows[0].task.as_str(), rows[0].removed), ("T1", true), "{rows:?}");
    assert_eq!((rows[1].task.as_str(), rows[1].removed), ("T2", false));
    assert!(rows[1].why.contains("not committed"), "{}", rows[1].why);
    assert!(!Path::new(&t1.path).exists() && Path::new(&t2.path).exists());
    let project = std::fs::canonicalize(&w.project).unwrap();
    assert!(git(&project, &["branch", "--list", &t1.branch]).contains("t1"), "the branch stays");
    let run = w.run(&id);
    assert_eq!((run.stack[0].worktree_state.as_str(), run.stack[1].worktree_state.as_str()), ("removed", "present"));
    assert_eq!(run.stack[0].commit_count, 1, "the commits are still on the branch");
}

#[tokio::test]
async fn a_coder_works_in_the_task_worktree() {
    let w = wf().await;
    gitify(&w);
    w.engine.set_config(EngineConfig { park_chunk: std::time::Duration::from_millis(25), ..w.engine.config() });
    let fake = Arc::new(FakeCoder::default());
    *fake.agent.lock().unwrap() = Some(w.agent.clone());
    w.agent.set_coder_launcher(fake.clone());
    let text = "name: codediso\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: coder, profile: claude-edit}\n    isolation: worktree\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: wrap\n    role: orchestrator\n    do: summary\n";
    w.defs.lock().unwrap().insert("codediso".into(), text.into());
    fake.play(Play::Report(&["a.rs"], REPORT));
    w.model.script("Review T1: build it", vec![pass()]);
    let id = w.start("codediso", "build it").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    let tree = run.tasks[0].worktree.clone().unwrap();
    assert_eq!(tree.n, 1);
    let job = fake.started.lock().unwrap().remove(0);
    assert_eq!(job.project.to_string_lossy(), tree.path, "the coder's folder is the worktree");
    assert!(Path::new(&tree.path).join(".git").exists());
    assert_eq!(run.tasks[0].state, TaskState::Done);
}
