//! Protected paths of a run (workflows.md section 31, security work): no worker changes what the owner protects. The file tools refuse
//! it, a round that changed it is not accepted and no check runs, and nothing takes a protection away.

use kagent_core::workflow::protect::By;
use kagent_core::workflow::RunState;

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
