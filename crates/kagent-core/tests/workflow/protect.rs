//! Protected paths of a run (workflows.md section 31, security work): no worker changes what the owner protects. The file tools refuse
//! it, a round that changed it is not accepted and no check runs, and nothing takes a protection away.

use kagent_core::workflow::protect::By;
use kagent_core::workflow::RunState;
use serde_json::json;

use super::rig::*;

const IMPL: &str = "Implement T1: build it";
const REVIEW: &str = "Review T1: build it";

/// A definition with an implementer that protects `list` (YAML), `extra` lines of its step, a reviewer and the `checks:` block.
fn def(list: &str, extra: &str, checks: &str) -> String {
    format!("name: prot\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {{kind: subagent, profile: implementer}}\n    protect: {list}\n{extra}  - id: review\n    role: reviewer\n    for_each: task\n    worker: {{kind: subagent, profile: reviewer}}\n    on_changes: {{back_to: build, max_rounds: 4, then: owner}}\n  - id: wrap\n    role: orchestrator\n    do: summary\n{checks}")
}

async fn prot(list: &str) -> Wf {
    let w = wf().await;
    w.defs.lock().unwrap().insert("prot".into(), def(list, "", ""));
    w
}

fn patterns(run: &kagent_core::workflow::Run) -> Vec<(&str, By)> {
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

fn ran(w: &Wf, tool: &str) -> usize {
    w.spans.lock().unwrap().entries.iter().filter(|(n, _, _)| *n == tool).count()
}

fn write(path: &str) -> Step {
    Step::Say(tool("write_file", json!({"path": path, "content": "x"})))
}

/// The files of a project with a script worth protecting.
fn files(w: &Wf) {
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
