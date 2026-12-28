//! Protected paths of a run (workflows.md section 31, security work): no worker changes what the owner protects. The file tools refuse
//! it, a round that changed it is not accepted and no check runs, and nothing takes a protection away.

use std::sync::Arc;

use kagent_core::workflow::protect::By;
use kagent_core::workflow::model::Severity;
use kagent_core::workflow::{Decision, Engine, EngineError, RunState, StartRequest, TaskState};
use serde_json::json;
use tokio::sync::Notify;

use super::checks::{approve, script};
use super::rig::*;
use super::worktree::{git, gitify};

pub const IMPL: &str = "Implement T1: build it";
pub const REVIEW: &str = "Review T1: build it";

/// A definition with an implementer that protects `list` (YAML), `extra` lines of its step, a reviewer and the `checks:` block.
pub fn def(list: &str, extra: &str, checks: &str) -> String {
    format!("name: prot\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {{kind: subagent, profile: implementer}}\n    protect: {list}\n{extra}  - id: review\n    role: reviewer\n    for_each: task\n    worker: {{kind: subagent, profile: reviewer}}\n    on_changes: {{back_to: build, max_rounds: 4, then: owner}}\n  - id: wrap\n    role: orchestrator\n    do: summary\n{checks}")
}

pub async fn prot(list: &str) -> Wf {
    let w = wf().await;
    w.defs.lock().unwrap().insert("prot".into(), def(list, "", ""));
    w
}

pub fn patterns(run: &kagent_core::workflow::Run) -> Vec<(&str, By)> {
    run.protected.iter().map(|p| (p.pattern.as_str(), p.by)).collect()
}

#[tokio::test]
async fn the_patterns_are_copied_to_the_run_and_told_to_the_worker() {
    let w = prot("[scripts/gate.sh, \".env\"]").await;
    w.model.script(IMPL, vec![say("done")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    // Another file of the same name during the run changes nothing: the run enforces its copy.
    w.defs.lock().unwrap().insert("prot".into(), def("[other]", "", ""));
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(patterns(&run), [("scripts/gate.sh", By::Definition), (".env", By::Definition)]);
    let brief = &w.model.of(IMPL)[0].users[0];
    assert!(brief.contains("the owner protects these paths for this run") && brief.contains("scripts/gate.sh, .env"), "{brief}");
    assert!(!w.model.of(REVIEW)[0].users[0].contains("the owner protects these paths"), "a reviewer changes nothing anyway");
}

pub fn ran(w: &Wf, tool: &str) -> usize {
    w.spans.lock().unwrap().entries.iter().filter(|(n, _, _)| *n == tool).count()
}

pub fn write(path: &str) -> Step {
    Step::Say(tool("write_file", json!({"path": path, "content": "x"})))
}

/// The files of a project with a script worth protecting.
pub fn files(w: &Wf) {
    for d in ["scripts", "src"] {
        std::fs::create_dir_all(w.project.join(d)).unwrap();
    }
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 1\n").unwrap();
    std::fs::write(w.project.join("src/a.rs"), "// a\n").unwrap();
}

#[tokio::test]
async fn a_write_to_a_protected_path_is_refused_with_the_blocked_sentence_and_recorded() {
    let w = prot("[scripts/gate.sh]").await;
    files(&w);
    w.model.script(IMPL, vec![write("scripts/gate.sh"), write("src/a.rs"), say("done")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(ran(&w, "write_file"), 1, "only the write of the other file ran");
    let refused = &run.tasks[0].write_refusals;
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!((refused[0].how.as_str(), refused[0].tool.as_str(), refused[0].path.as_str(), refused[0].round), ("protect", "write_file", "scripts/gate.sh", 1));
    let session = w.session_of(&id, "T1", "implementer");
    let said = w.store.load_messages(&session).await.unwrap().into_iter().map(|m| m.content).collect::<Vec<_>>().join("\n");
    assert!(said.contains("not executed: scripts/gate.sh is protected by the owner for this run and no worker may change it. Do not try another way.") && said.contains("`Blocked: scripts/gate.sh is protected`"), "{said}");
}

#[tokio::test]
async fn a_protected_path_wins_over_may_change() {
    let w = wf().await;
    files(&w);
    w.defs.lock().unwrap().insert("prot".into(), format!("name: prot\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {{kind: subagent, profile: planner}}\n{}", def("[scripts/gate.sh]", "    write_set: required\n", "").split_once("steps:\n").unwrap().1));
    w.model.script("Plan: build it", vec![plan(&[("T1", &[], &["scripts/**"])])]);
    w.model.script("Implement T1: Title T1", vec![write("scripts/gate.sh"), write("scripts/new.sh"), write("src/a.rs"), say("done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    let how: Vec<(&str, &str)> = run.tasks[0].write_refusals.iter().map(|r| (r.how.as_str(), r.path.as_str())).collect();
    assert_eq!(how, [("protect", "scripts/gate.sh"), ("tool", "src/a.rs")]);
    assert_eq!(ran(&w, "write_file"), 1);
}

#[tokio::test]
async fn a_task_without_a_write_set_is_still_guarded() {
    let w = prot("[\".env\"]").await;
    w.model.script(IMPL, vec![Step::Say(tool("write_file", json!({"file_path": ".env", "content": "x"}))), Step::Say(tool("shell", json!({"command": "git commit -m x"}))), say("done")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    assert!(run.tasks[0].may_change.is_none());
    assert_eq!((run.tasks[0].write_refusals.len(), run.tasks[0].write_refusals[0].path.as_str()), (1, ".env"));
    assert_eq!((ran(&w, "write_file"), ran(&w, "shell")), (0, 1), "the rules of a write-set do not come with a protection");
}

#[tokio::test]
async fn a_symlink_and_a_dotdot_path_to_a_protected_file_are_refused() {
    let w = prot("[scripts/gate.sh]").await;
    files(&w);
    std::os::unix::fs::symlink("../scripts/gate.sh", w.project.join("src/link")).unwrap();
    std::os::unix::fs::symlink(w.project.join("scripts"), w.project.join("src/dir")).unwrap();
    std::os::unix::fs::symlink("loop", w.project.join("src/loop")).unwrap();
    let absolute = w.project.join("scripts/gate.sh").to_string_lossy().to_string();
    w.model.script(IMPL, vec![write("src/link"), write("src/dir/gate.sh"), write("src/../scripts/gate.sh"), write(&absolute), write("src/loop"), say("done")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    let run = w.until_state(&id, RunState::Done).await;
    let refused = &run.tasks[0].write_refusals;
    assert!(refused.len() == 5 && refused.iter().all(|r| r.how == "protect"), "{refused:?}");
    assert_eq!(ran(&w, "write_file"), 0);
}

/// Two implementer rounds that wait for the test, which leaves in the folder what a shell command of the worker would.
pub async fn two_rounds(w: &Wf) -> (String, Arc<Notify>, Arc<Notify>) {
    let (one, two) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script(IMPL, vec![gate(&one, "report 1"), gate(&two, "report 2\nf1: fixed - it is back as it was"), say("report 3\nf2: fixed - done")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    (id, one, two)
}

pub async fn asked(w: &Wf, n: usize) {
    until(10, &format!("round {n} runs"), || w.model.of(IMPL).len() == n).await;
}

#[tokio::test]
async fn a_shell_write_to_a_protected_file_refuses_the_round_and_no_check_runs() {
    let w = wf().await;
    files(&w);
    script(&w.project, "check.sh", "touch ran");
    w.defs.lock().unwrap().insert("prot".into(), def("[scripts/gate.sh]", "", "checks:\n  - name: unit\n    argv: [sh, check.sh]\n"));
    let (one, two) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    w.model.script(IMPL, vec![gate(&one, "report 1"), gate(&two, "report 2\nf1: fixed - it is back as it was")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    approve(&w, &id);
    asked(&w, 1).await;
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    one.notify_one();
    asked(&w, 2).await;
    let t = w.task(&id, "T1");
    assert!(!w.project.join("ran").exists(), "no check ran on a round that is not accepted");
    assert!(t.rounds.len() == 1 && t.rounds[0].checks.is_empty(), "{:?}", t.rounds);
    let f = &t.rounds[0].findings;
    assert_eq!((f.len(), f[0].severity, f[0].file.as_str(), f[0].what.as_str()), (1, Severity::Must, "scripts/gate.sh", "scripts/gate.sh is protected: undo your change to it"));
    assert!(t.write_refusals.iter().any(|r| r.how == "protect_diff" && r.path == "scripts/gate.sh"), "{:?}", t.write_refusals);
    assert!(w.model.of(REVIEW).is_empty(), "no reviewer either");
    assert!(w.model.of(IMPL)[1].users.iter().any(|u| u.contains("scripts/gate.sh is protected: undo your change to it")), "the same worker is told");
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 1\n").unwrap();
    two.notify_one();
    w.until_state(&id, RunState::Done).await;
    assert!(w.project.join("ran").exists(), "undone: the round is accepted and the check runs");
}

#[tokio::test]
async fn a_change_that_is_not_undone_does_not_become_the_new_normal_and_the_second_violation_goes_to_the_owner() {
    a_second_violation(true).await;
}

#[tokio::test]
async fn a_second_violation_sends_the_task_to_the_owner() {
    a_second_violation(false).await;
}

/// Round 1 changes a protected file. `leave`: round 2 leaves it so; else round 2 undoes it and changes another one.
async fn a_second_violation(leave: bool) {
    let w = prot("[scripts/gate.sh, keep]").await;
    files(&w);
    let (id, one, two) = two_rounds(&w).await;
    asked(&w, 1).await;
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    one.notify_one();
    asked(&w, 2).await;
    if !leave {
        std::fs::write(w.project.join("scripts/gate.sh"), "exit 1\n").unwrap();
        std::fs::write(w.project.join("keep"), "x").unwrap();
    }
    two.notify_one();
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert_eq!((t.round, t.rounds.len()), (2, 2), "at once, before the limit of 4 rounds");
    let path = if leave { "scripts/gate.sh" } else { "keep" };
    until(5, "the notice", || w.notices().iter().any(|n| n.contains(&format!("task T1: its worker changed the protected path {path} twice")))).await;
    // One more round of the owner's does not accept it either while it stands.
    w.engine.decide(&id, "T1", Decision::MoreRound).await.unwrap();
    until(10, "round 3 is refused", || w.task(&id, "T1").rounds.len() == 3).await;
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert!(t.rounds.len() == 3 && t.rounds[2].findings.iter().any(|f| f.file == path), "{:?}", t.rounds);
    assert!(w.model.of(REVIEW).is_empty());
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn an_ignored_protected_file_changed_by_the_shell_is_caught_without_git_status() {
    let w = prot("[\".env\"]").await;
    gitify(&w);
    std::fs::write(w.project.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(w.project.join(".env"), "KEY=owner\n").unwrap();
    git(&w.project, &["add", ".gitignore"]);
    git(&w.project, &["commit", "-q", "-m", "ignore"]);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    std::fs::write(w.project.join(".env"), "KEY=worker\n").unwrap();
    assert_eq!(git(&w.project, &["status", "--porcelain"]), "", "git does not see it");
    one.notify_one();
    asked(&w, 2).await;
    let t = w.task(&id, "T1");
    assert_eq!(t.rounds[0].findings[0].file, ".env");
    let kept = serde_json::to_string(&w.run(&id)).unwrap();
    assert!(!kept.contains("KEY=") && kept.contains("protectBase"), "a hash is kept, never the content");
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_project_without_git_is_still_checked() {
    let w = prot("[scripts]").await;
    files(&w);
    assert!(!w.project.join(".git").exists());
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    std::fs::write(w.project.join("src/a.rs"), "// changed\n").unwrap();
    one.notify_one();
    asked(&w, 2).await;
    let files: Vec<String> = w.task(&id, "T1").rounds[0].findings.iter().map(|f| f.file.clone()).collect();
    assert_eq!(files, ["scripts/gate.sh"], "and nothing else is blamed");
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_created_file_under_a_protected_folder_and_a_deleted_one_are_violations() {
    let w = prot("[scripts, \"src/*.rs\", later.txt]").await;
    files(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    std::fs::write(w.project.join("scripts/new.sh"), "x").unwrap();
    std::fs::remove_file(w.project.join("src/a.rs")).unwrap();
    std::fs::write(w.project.join("later.txt"), "x").unwrap();
    one.notify_one();
    asked(&w, 2).await;
    let files: Vec<String> = w.task(&id, "T1").rounds[0].findings.iter().map(|f| f.file.clone()).collect();
    assert_eq!(files, ["later.txt", "scripts/new.sh", "src/a.rs"]);
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_protected_path_that_cannot_be_read_accepts_nothing() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    std::fs::create_dir(w.project.join("scripts/many")).unwrap();
    for i in 0..5001 {
        std::fs::write(w.project.join(format!("scripts/many/{i}")), "").unwrap();
    }
    one.notify_one();
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    assert!(t.error.contains("could not be checked, so nothing was accepted: more than 5000 files are protected"), "{}", t.error);
    assert!(w.model.of(REVIEW).is_empty());
}

#[tokio::test]
async fn protected_files_over_the_byte_cap_accept_nothing() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    // The change to the small file must not get through because the large one (sparse, no disk used) cannot be hashed.
    std::fs::File::create(w.project.join("scripts/big")).unwrap().set_len(4 * 1024 * 1024 * 1024 + 1).unwrap();
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    one.notify_one();
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    assert!(t.error.contains("nothing was accepted: the protected files are larger than 4 GiB together"), "{}", t.error);
    assert!(t.rounds.is_empty() && w.model.of(REVIEW).is_empty(), "{:?}", t.rounds);
}

#[tokio::test]
async fn in_a_worktree_the_round_is_not_committed() {
    let w = wf().await;
    w.defs.lock().unwrap().insert("prot".into(), def("[README.md]", "    isolation: worktree\n", ""));
    let head = gitify(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    let tree = std::path::PathBuf::from(w.task(&id, "T1").worktree.unwrap().path);
    std::fs::write(tree.join("README.md"), "changed\n").unwrap();
    std::fs::write(tree.join("work.txt"), "work\n").unwrap();
    one.notify_one();
    asked(&w, 2).await;
    assert_eq!(git(&tree, &["rev-parse", "HEAD"]), head, "nothing of the round was committed");
    assert!(w.task(&id, "T1").rounds[0].commit.is_none());
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_coding_agent_of_a_team_is_held_by_the_round_check() {
    use super::team_rig::{team, team_plan, Act, CLAUDE, CODEX, REPORT};
    let (w, fake) = team("duo", &format!("{CLAUDE}{CODEX}"), 1).await;
    gitify(&w);
    let yaml = w.defs.lock().unwrap()["duo"].replace("    write_set: required\n", "    write_set: required\n    protect: [README.md]\n");
    w.defs.lock().unwrap().insert("duo".into(), yaml);
    fake.act("claude-plan", Act::Say(team_plan(&[("T1", &[], "**", json!("codex"))])));
    fake.act("codex-edit", Act::Write(vec![("README.md", "one\n".into())], REPORT));
    fake.act("codex-edit", Act::Write(vec![("README.md", "two\n".into())], "Result: tried\nVerified: none\nNot verified: all\nOpen questions: none\nf1: fixed - done"));
    let id = w.start("duo", "build it").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert!(t.rounds.iter().all(|r| r.commit.is_none() && r.findings[0].what.starts_with("README.md is protected")), "{:?}", t.rounds);
    assert!(w.run(&id).joined.is_none(), "nothing was joined");
    let brief = &fake.jobs_of("codex-edit")[0].text;
    assert!(brief.contains("the owner protects these paths for this run"), "{brief}");
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_blocked_line_after_a_refusal_sends_the_task_to_the_owner() {
    let w = prot("[scripts/gate.sh]").await;
    files(&w);
    w.model.script(IMPL, vec![write("scripts/gate.sh"), say("Result: nothing\nBlocked: scripts/gate.sh is protected\nI would have fixed the exit code.")]);
    let id = w.start("prot", "build it").await.id;
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    assert_eq!((t.round, t.rounds.len()), (1, 1));
    until(5, "the notice", || w.notices().iter().any(|n| n.contains("task T1: its worker reports it is blocked by a protected path: Blocked: scripts/gate.sh is protected"))).await;
    assert!(w.model.of(REVIEW).is_empty());
    w.engine.stop_run(&id).await.unwrap();
    // The line alone, without a refusal of KAgent's in the round, is only text.
    let w = prot("[scripts/gate.sh]").await;
    w.model.script(IMPL, vec![say("Blocked: scripts/gate.sh is protected")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    w.until_state(&id, RunState::Done).await;
}

#[tokio::test]
async fn more_than_5000_files_refuses_the_start() {
    let w = prot("[many]").await;
    std::fs::create_dir(w.project.join("many")).unwrap();
    for i in 0..5001 {
        std::fs::write(w.project.join(format!("many/{i}")), "").unwrap();
    }
    let e = w.engine.start_run(StartRequest { workflow: "prot".into(), project: w.project.to_string_lossy().to_string(), goal: "build it".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false }).await.unwrap_err();
    assert!(matches!(&e, EngineError::Invalid(m) if m == "protect: more than 5000 files are protected: narrow the patterns"), "{e}");
    assert!(w.engine.list(None).is_empty() && w.model.requests() == 0);
}

pub fn list(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn a_protection_added_during_a_run_holds_from_the_next_call_and_does_not_blame_the_running_round() {
    // The definition protects nothing: the run gets its first protection while a round runs.
    let w = prot("[]").await;
    files(&w);
    let (one, two) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let blocked = Step::Gate(one.clone(), tool("write_file", json!({"path": "scripts/gate.sh", "content": "x"})));
    w.model.script(IMPL, vec![blocked, gate(&two, "report 1"), say("report 2\nf1: fixed - undone")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    asked(&w, 1).await;
    // Changed before the owner protects it: not a violation.
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 2\n").unwrap();
    let run = w.engine.protect_add(&id, &list(&["scripts/", "src/a.rs"])).await.unwrap();
    assert_eq!(patterns(&run), [("scripts", By::Owner), ("src/a.rs", By::Owner)]);
    one.notify_one();
    asked(&w, 2).await;
    assert_eq!(ran(&w, "write_file"), 0, "the next call of the running worker is refused");
    assert_eq!(w.task(&id, "T1").write_refusals[0].how, "protect");
    // Changed after: a violation, and only that one.
    std::fs::write(w.project.join("src/a.rs"), "// changed\n").unwrap();
    two.notify_one();
    until(10, "the round is refused", || !w.task(&id, "T1").rounds.is_empty()).await;
    let files: Vec<String> = w.task(&id, "T1").rounds[0].findings.iter().map(|f| f.file.clone()).collect();
    assert_eq!(files, ["src/a.rs"]);
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn a_change_that_was_a_violation_already_is_not_excused_by_an_added_pattern() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    std::fs::write(w.project.join("scripts/new.sh"), "x").unwrap();
    w.engine.protect_add(&id, &list(&["scripts/new.sh", "scripts/gate.sh", "**/*.sh"])).await.unwrap();
    one.notify_one();
    asked(&w, 2).await;
    let files: Vec<String> = w.task(&id, "T1").rounds[0].findings.iter().map(|f| f.file.clone()).collect();
    assert_eq!(files, ["scripts/gate.sh", "scripts/new.sh"]);
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn an_added_protection_is_checked_and_a_run_that_ended_takes_none() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, _one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    for bad in [&["ok", "../x"][..], &[], &["/etc"], &[".git"]] {
        assert!(matches!(w.engine.protect_add(&id, &list(bad)).await, Err(EngineError::Invalid(m)) if m.starts_with("protect")), "{bad:?}");
    }
    assert_eq!(w.run(&id).protected.len(), 1, "nothing of a refused list is added");
    assert_eq!(w.engine.protect_add(&id, &list(&["scripts/"])).await.unwrap().protected.len(), 1, "not added twice");
    for n in 0..2 {
        let many: Vec<String> = (0..49).map(|i| format!("f{n}_{i}")).collect();
        w.engine.protect_add(&id, &many).await.unwrap();
    }
    assert!(matches!(w.engine.protect_add(&id, &list(&["a", "b"])).await, Err(EngineError::Invalid(m)) if m.contains("at most 100")));
    assert_eq!(w.run(&id).protected.len(), 99);
    w.engine.stop_run(&id).await.unwrap();
    assert!(matches!(w.engine.protect_add(&id, &list(&["late"])).await, Err(EngineError::Conflict(m)) if m.contains("the run is stopped")));
    assert!(matches!(w.engine.protect_add("run_x", &list(&["late"])).await, Err(EngineError::NotFound(_))));
}

/// A second engine over the same folder: the daemon after a restart.
pub fn restarted(w: &Wf) -> Arc<Engine> {
    let engine = Engine::new(w.agent.clone(), w.dir.path().join("runs"), Arc::new(lookup_profile), definitions(w.defs.clone()));
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    engine.set_pin_key(PIN_KEY.to_vec());
    engine.recover();
    engine
}

#[tokio::test]
async fn nothing_removes_a_protection() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    w.engine.protect_add(&id, &list(&[".env"])).await.unwrap();
    // The definition loses its patterns while the run goes; the run is paused, stored, read by another daemon and continued.
    w.defs.lock().unwrap().insert("prot".into(), def("[]", "", ""));
    std::fs::write(w.project.join("scripts/gate.sh"), "exit 0\n").unwrap();
    w.engine.pause_run(&id).await.unwrap();
    one.notify_one();
    let next = restarted(&w);
    let run = next.get(&id).unwrap();
    assert_eq!(patterns(&run), [("scripts", By::Definition), (".env", By::Owner)]);
    assert_eq!(run.protected, w.run(&id).protected);
    w.model.script(IMPL, vec![say("report 1")]);
    next.continue_run(&id).await.unwrap();
    until(10, "the change of before the pause is still a violation", || next.get(&id).unwrap().tasks[0].write_refusals.iter().any(|r| r.how == "protect_diff" && r.path == "scripts/gate.sh")).await;
    assert_eq!(next.get(&id).unwrap().protected, run.protected);
    next.stop_run(&id).await.unwrap();
    assert_eq!(next.get(&id).unwrap().protected, run.protected, "a stopped run keeps its record");
}

#[tokio::test]
async fn a_rerun_keeps_every_protection() {
    let w = prot("[scripts]").await;
    files(&w);
    let (id, _one, _two) = two_rounds(&w).await;
    asked(&w, 1).await;
    w.engine.protect_add(&id, &list(&["src/*.rs", ".env"])).await.unwrap();
    w.engine.stop_run(&id).await.unwrap();
    w.defs.lock().unwrap().insert("prot".into(), def("[]", "", ""));
    let hold = Arc::new(Notify::new());
    w.model.script(IMPL, vec![gate(&hold, "report")]);
    let new = w.engine.rerun(&id, true).await.unwrap();
    assert_ne!(new.id, id);
    assert_eq!(new.protected, w.run(&id).protected);
    assert_eq!(patterns(&new), [("scripts", By::Definition), ("src/*.rs", By::Owner), (".env", By::Owner)]);
    w.engine.stop_run(&new.id).await.unwrap();
}
