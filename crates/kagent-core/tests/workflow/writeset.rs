//! A write-set and an action list per task (workflows.md section 25.6, OH-3): the file tool and the shell refuse what is outside, the
//! diff of a round is checked before it is accepted, an overlapping plan is refused before approval, a task with `[edit, test]` cannot
//! commit, and a definition or a stored run without the fields behaves as before.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use kagent_core::workflow::writeset::Action;
use kagent_core::workflow::{RunState, Task, TaskState};
use serde_json::{json, Value};
use tokio::sync::Notify;

use super::rig::*;

const IMPL: &str = "Implement T1: Title T1";

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// The project as a git repository with one commit.
fn repo(w: &Wf) {
    std::fs::create_dir_all(w.project.join("src")).unwrap();
    std::fs::write(w.project.join("src/lib.rs"), "// lib\n").unwrap();
    git(&w.project, &["init", "-q"]);
    git(&w.project, &["add", "--all"]);
    git(&w.project, &["commit", "-q", "-m", "start"]);
}

/// A plan whose tasks have these write-sets and actions: (id, depends_on, may_change, actions).
type PlannedTask<'a> = (&'a str, &'a [&'a str], &'a [&'a str], Option<&'a [&'a str]>);
fn planned(tasks: &[PlannedTask]) -> Step {
    let items: Vec<Value> = tasks
        .iter()
        .map(|(id, deps, set, actions)| {
            let mut t = json!({"id": id, "title": format!("Title {id}"), "description": format!("do {id}"), "done_when": [format!("{id} works")], "depends_on": deps, "files": [], "may_change": set});
            if let Some(a) = actions {
                t["actions"] = json!(a);
            }
            t
        })
        .collect();
    say(&format!("```json\n{}\n```", json!({"summary": "s", "tasks": items})))
}

/// A run of the shipped plan-implement-review (it asks for write-sets) with one task, approved; its implementer runs `script`.
async fn one_task(w: &Wf, set: &[&str], actions: Option<&[&str]>, script: Vec<Step>, review: Vec<Step>) -> String {
    w.model.script("Plan: build the thing", vec![planned(&[("T1", &[], set, actions)])]);
    w.model.script(IMPL, script);
    w.model.script("Review T1: Title T1", review);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    id
}

fn ran(w: &Wf, tool: &str) -> usize {
    w.spans.lock().unwrap().entries.iter().filter(|(n, _, _)| *n == tool).count()
}

#[tokio::test]
async fn a_write_outside_the_set_is_refused_by_the_file_tool_and_recorded() {
    let w = wf().await;
    let script = vec![
        Step::Say(tool("write_file", json!({"path": "README.md", "content": "x"}))),
        Step::Say(tool("write_file", json!({"path": "src/../../elsewhere.rs", "content": "x"}))),
        Step::Say(tool("write_file", json!({"path": "src/Auth.rs", "content": "x"}))),
        Step::Say(tool("write_file", json!({"path": ".git/hooks/pre-commit", "content": "x"}))),
        Step::Say(tool("write_file", json!({"path": "src/auth.rs", "content": "x"}))),
        say("report"),
    ];
    let id = one_task(&w, &["src/auth.rs", "tests/**"], None, script, vec![pass()]).await;
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(ran(&w, "write_file"), 1, "only the write inside the set ran");
    let refused = &run.tasks[0].write_refusals;
    assert_eq!(refused.len(), 4, "{refused:?}");
    assert!(refused.iter().all(|r| r.how == "tool" && r.tool == "write_file"));
    assert!(refused[0].why.contains("README.md is outside this task's may_change (src/auth.rs, tests/**)"), "{}", refused[0].why);
    assert!(refused[1].why.contains("outside the task's folder"), "`..` out of the folder: {}", refused[1].why);
    assert_eq!(refused[2].path, "src/Auth.rs", "case-sensitive");
    assert!(refused[3].why.contains("under .git or .kagent"));
    // The worker read the refusal as the result of its call, with what to do instead.
    let seen = w.model.of(IMPL);
    assert!(seen[1].n_messages > seen[0].n_messages);
    assert_eq!(run.tasks[0].may_change.as_deref(), Some(&["src/auth.rs".to_string(), "tests/**".to_string()][..]));
}

#[tokio::test]
async fn a_task_with_edit_and_test_cannot_commit() {
    let w = wf().await;
    repo(&w);
    let release = Arc::new(Notify::new());
    let script = vec![
        Step::Say(tool("shell", json!({"command": "git add -A && git commit -m 'my work'"}))),
        Step::Say(tool("shell", json!({"command": "git push origin main"}))),
        Step::Say(tool("shell", json!({"command": "cargo test"}))),
        gate(&release, "report"),
    ];
    let id = one_task(&w, &["src/**"], Some(&["edit", "test"]), script, vec![pass()]).await;
    until(10, "the worker at its report", || w.model.of(IMPL).len() == 4).await;
    assert_eq!(ran(&w, "shell"), 1, "only cargo test ran");
    let refused = w.task(&id, "T1").write_refusals;
    assert!(refused[0].why.contains("do not include commit (git commit)") && refused[1].why.contains("never pushes"), "{refused:?}");
    // A commit made another way is found on the diff: the round is not accepted and the owner decides.
    std::fs::write(w.project.join("src/lib.rs"), "// changed\n").unwrap();
    git(&w.project, &["commit", "-q", "-am", "sneaked in"]);
    release.notify_one();
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert!(t.write_refusals.iter().any(|r| r.how == "diff" && r.why.contains("the worker committed")), "{:?}", t.write_refusals);
    assert!(w.model.of("Review T1: Title T1").is_empty(), "no review of a round that was not accepted");
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_change_outside_the_set_on_the_diff_sends_the_round_back() {
    let w = wf().await;
    repo(&w);
    let (first, second) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let id = one_task(&w, &["src/**"], None, vec![gate(&first, "report 1"), gate(&second, "report 2\nf1: fixed - README.md is back as it was")], vec![pass()]).await;
    until(10, "round 1 runs", || w.model.of(IMPL).len() == 1).await;
    // What a shell command of the worker would leave: one file in the set, one outside.
    std::fs::write(w.project.join("src/new.rs"), "// new\n").unwrap();
    std::fs::write(w.project.join("README.md"), "changed by the worker\n").unwrap();
    first.notify_one();
    let t = w.until_task(&id, "T1", TaskState::Changes).await;
    let finding = &t.rounds[0].findings[0];
    assert_eq!((finding.file.as_str(), finding.what.as_str()), ("README.md", "README.md is outside may_change"));
    assert!(t.write_refusals.iter().any(|r| r.how == "diff" && r.path == "README.md"));
    until(10, "round 2 runs", || w.model.of(IMPL).len() == 2).await;
    assert!(w.model.of(IMPL)[1].users.iter().any(|u| u.contains("README.md is outside may_change")), "the finding goes back to the worker");
    std::fs::remove_file(w.project.join("README.md")).unwrap();
    second.notify_one();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.tasks[0].round, 2);
}

#[tokio::test]
async fn an_overlapping_plan_is_refused_before_approval() {
    let w = wf().await;
    w.defs.lock().unwrap().insert(
        "par".into(),
        "name: par\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {kind: subagent, profile: planner}\n    gate: owner\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n    parallel: 2\n    write_set: required\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n".into(),
    );
    let overlapping = planned(&[("T1", &[], &["src/auth/**"], None), ("T2", &[], &["src/auth/login.rs"], None), ("T3", &["T1"], &["src/auth/x.rs"], None)]);
    let fixed = planned(&[("T1", &[], &["src/auth/**"], None), ("T2", &["T1"], &["src/auth/login.rs"], None), ("T3", &[], &["docs/**"], Some(&["edit"]))]);
    w.model.script("Plan: build the thing", vec![overlapping, fixed]);
    let id = w.start("par", "build the thing").await.id;
    let run = w.until_state(&id, RunState::AwaitingApproval).await;
    let repair = w.model.of("Plan: build the thing")[1].users.join("\n");
    assert!(repair.contains("T1 `src/auth/**` and T2 `src/auth/login.rs` overlap and can run at the same time"), "{repair}");
    assert!(!repair.contains("T3 `"), "T3 depends on T1: they never run at the same time");
    assert_eq!(run.tasks[2].actions, Some(vec![Action::Edit]));
    assert_eq!(run.rejections, 0, "the check is not one of the owner's rejections");
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_plan_without_write_sets_or_with_commit_is_sent_back() {
    let w = wf().await;
    let bare = say("```json\n{\"summary\": \"s\", \"tasks\": [{\"id\": \"T1\", \"title\": \"t\", \"description\": \"d\", \"done_when\": [\"x\"], \"depends_on\": [], \"files\": []}]}\n```");
    let commit = planned(&[("T1", &[], &["src"], Some(&["edit", "commit"]))]);
    w.model.script("Plan: build the thing", vec![bare, commit]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Failed).await;
    let repair = w.model.of("Plan: build the thing")[1].users.join("\n");
    assert!(repair.contains("tasks[0].may_change: every task needs the paths it may change"), "{repair}");
    assert!(run.reason.contains("the workflow does not let workers commit"), "{}", run.reason);
    let schema = w.model.of("Plan: build the thing")[1].schema.clone().unwrap();
    assert_eq!(schema["properties"]["tasks"]["items"]["required"].as_array().unwrap().last().unwrap(), "may_change");
}

#[tokio::test]
async fn old_definitions_and_stored_runs_behave_as_before() {
    let w = wf().await;
    // `implement-review` has no planner and no write_set: the one task is not limited, its write_file runs anywhere.
    w.model.script(IMPL.replace("Title T1", "build the thing").as_str(), vec![Step::Say(tool("write_file", json!({"path": "README.md", "content": "x"}))), say("report")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("implement-review", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks[0].may_change.is_none() && run.tasks[0].write_refusals.is_empty());
    assert_eq!(ran(&w, "write_file"), 1);
    // A task stored before OH-3 loads without the fields, and writes none back.
    let old: Task = serde_json::from_value(json!({"id": "T1", "title": "t", "state": "done"})).unwrap();
    assert!(old.write_set().is_none());
    let text = serde_json::to_string(&old).unwrap();
    assert!(!text.contains("mayChange") && !text.contains("writeRefusals") && !text.contains("baseline") && !text.contains("talk"), "{text}");
}

/// A worker that replaces a file of the task folder that was there before it: KAgent's own line goes into the worker's record of
/// the run (agents.md section 2b), since a worker's answer is the report the engine parses. A file it creates is not named.
#[tokio::test]
async fn a_workers_replaced_files_reach_its_record() {
    let w = wf().await;
    std::fs::create_dir_all(w.project.join("src")).unwrap();
    std::fs::write(w.project.join("src/lib.rs"), "// the owner's\n").unwrap();
    let script = vec![
        Step::Say(tool("write_file", json!({"path": "src/lib.rs", "content": "x"}))),
        Step::Say(tool("write_file", json!({"path": "src/fresh.rs", "content": "x"}))),
        say("report"),
    ];
    let id = one_task(&w, &["src/**"], None, script, vec![pass()]).await;
    let run = w.until_state(&id, RunState::Done).await;
    let worker = run.tasks[0].workers.iter().find(|r| r.role == "implementer").unwrap();
    let line = worker.replaced.as_deref().unwrap_or_default();
    assert!(line.starts_with("Replaced 1 existing file this subagent did not write: ") && line.contains("src/lib.rs"), "{line:?}");
    assert!(!line.contains("fresh.rs"), "{line}");
    assert!(run.tasks[0].workers.iter().filter(|r| r.role == "reviewer").all(|r| r.replaced.is_none()), "the reviewer replaced nothing");
}
