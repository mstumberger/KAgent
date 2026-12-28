//! Unit tests of the definition (moved from definition.rs).

use super::*;

fn known(kind: Kind, name: &str) -> bool {
    match kind {
        Kind::Subagent => matches!(name, "planner" | "implementer" | "reviewer" | "general"),
        Kind::Coder => matches!(name, "claude-plan" | "claude-edit"),
    }
}

const FULL: &str = "name: full\ndescription: d\nsteps:\n  - id: plan\n    role: planner\n    worker: {kind: subagent, profile: planner}\n    gate: owner\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: wrap\n    role: orchestrator\n    do: summary\n";

fn err(text: &str) -> String {
    Definition::parse(text, "full", &known).unwrap_err()
}

#[test]
fn a_full_definition_is_read() {
    let d = Definition::parse(FULL, "full", &known).unwrap();
    assert_eq!((d.steps.len(), d.max_rounds(), d.parallel(), d.gated()), (4, 3, 1, true));
}

#[test]
fn every_rule_names_the_field() {
    assert!(err(&FULL.replace("name: full", "name: other")).starts_with("name: `other` must equal the file name"));
    assert!(err(&FULL.replace("role: planner", "role: boss")).contains("steps[0]: unknown variant `boss`"));
    assert!(err(&FULL.replace("gate: owner", "gate: owner\n    colour: red")).contains("steps[0]: unknown field `colour`"));
    assert!(err(&FULL.replace("max_rounds: 3", "max_rounds: 9")).starts_with("steps[2].on_changes.max_rounds: 1 to 5, not 9"));
    assert!(err(&FULL.replace("back_to: build", "back_to: nope")).starts_with("steps[2].on_changes.back_to: no step 'nope'"));
    assert!(err(&FULL.replace("back_to: build", "back_to: plan")).starts_with("steps[2].on_changes.back_to: 'plan' must be an earlier implementer step"));
    assert!(err(&FULL.replace("profile: reviewer", "profile: ghost")).starts_with("steps[2].worker.profile: no profile 'ghost'"));
    assert!(err(&FULL.replace("for_each: task\n    worker: {kind: subagent, profile: implementer}", "worker: {kind: subagent, profile: implementer}")).starts_with("steps[1].for_each"));
    assert!(err(&FULL.replace("    gate: owner\n", "    gate: owner\n    parallel: 2\n")).starts_with("steps[0].parallel: only the implementer"));
    assert!(err(&FULL.replace("worker: {kind: subagent, profile: implementer}", "worker: {kind: subagent, profile: implementer}\n    parallel: 12")).starts_with("steps[1].parallel: 1 to 8, not 12"));
    assert!(err(&FULL.replace("worker: {kind: subagent, profile: planner}", "worker: {kind: subagent, profile: planner}\n    model: opus")).starts_with("steps[0].model: 'opus' is not a model ref"));
    assert!(err(&FULL.replace("{kind: subagent, profile: reviewer}", "{kind: subagent, profile: implementer}")).contains("a review by the same model is not a review"));
}

#[test]
fn protected_paths_are_the_implementers_and_each_bad_one_is_named() {
    let with = |list: &str| FULL.replace("worker: {kind: subagent, profile: implementer}", &format!("worker: {{kind: subagent, profile: implementer}}\n    protect: {list}"));
    let d = Definition::parse(&with("[scripts/gate.sh, \"tests/fixtures/**\", .env]"), "full", &known).unwrap();
    assert_eq!(d.steps[1].protect, ["scripts/gate.sh", "tests/fixtures/**", ".env"]);
    assert!(err(&with("[ok, \"../x\"]")).starts_with("steps[1].protect[1]: "));
    assert!(err(&with("[\".git/hooks\"]")).starts_with("steps[1].protect[0]: `.git/hooks` is under .git"));
    let planner = FULL.replace("worker: {kind: subagent, profile: planner}", "worker: {kind: subagent, profile: planner}\n    protect: [a]");
    assert_eq!(err(&planner), "steps[0].protect: only the implementer step has `protect`");
}

#[test]
fn the_same_profile_with_another_model_is_a_review() {
    let t = FULL.replace("{kind: subagent, profile: reviewer}", "{kind: subagent, profile: implementer}\n    model: \"a::b\"");
    assert!(Definition::parse(&t, "full", &known).is_ok());
}

#[test]
fn a_coding_agent_is_a_worker_with_a_coder_profile_and_a_worktree_is_refused_clearly() {
    let coder = FULL.replace("kind: subagent, profile: implementer", "kind: coder, profile: claude-edit");
    let d = Definition::parse(&coder, "full", &known).unwrap();
    assert_eq!(d.step(Role::Implementer).unwrap().worker, Some(WorkerRef { kind: Kind::Coder, profile: "claude-edit".into() }));
    // A profile of the subagents is no coder profile, and the other way round.
    let wrong = err(&FULL.replace("kind: subagent, profile: implementer", "kind: coder, profile: implementer"));
    assert!(wrong.starts_with("steps[1].worker.profile: no coding agent profile 'implementer'") && wrong.contains("claude-edit"), "{wrong}");
    assert!(err(&FULL.replace("kind: subagent, profile: reviewer", "kind: subagent, profile: claude-edit")).starts_with("steps[2].worker.profile: no profile 'claude-edit'"));
    // The model is the profile's own.
    assert!(err(&coder.replace("kind: coder, profile: claude-edit}", "kind: coder, profile: claude-edit}\n    model: \"a::b\"")).starts_with("steps[1].model: 'a::b' is a model ref of KAgent's providers"));
    // Planner and reviewer steps may be coders too (the engine checks their mode when the run starts).
    assert!(Definition::parse(&FULL.replace("kind: subagent, profile: planner", "kind: coder, profile: claude-plan"), "full", &known).is_ok());
    // A worktree per task is the implementer's (W5); on another step it is refused clearly.
    let isolated = FULL.replace("    for_each: task\n    worker: {kind: subagent, profile: implementer}", "    for_each: task\n    isolation: worktree\n    worker: {kind: subagent, profile: implementer}");
    assert!(Definition::parse(&isolated, "full", &known).unwrap().isolated());
    assert!(!Definition::parse(FULL, "full", &known).unwrap().isolated());
    assert!(err(&FULL.replace("    for_each: task\n    worker: {kind: subagent, profile: reviewer}", "    for_each: task\n    isolation: worktree\n    worker: {kind: subagent, profile: reviewer}")).contains("`worktree` is for the implementer step"));
}

#[test]
fn roles_are_unique_and_ordered() {
    let two = FULL.replace("  - id: wrap\n    role: orchestrator\n    do: summary\n", "  - id: build2\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n");
    assert!(err(&two).contains("a second implementer step"));
    let wrong = "name: full\ndescription: d\nsteps:\n  - id: a\n    role: reviewer\n    worker: {kind: subagent, profile: reviewer}\n  - id: b\n    role: planner\n    worker: {kind: subagent, profile: planner}\n";
    assert!(err(wrong).contains("the order is planner"));
}

#[test]
fn a_reviewer_after_an_implementer_needs_on_changes() {
    let t = FULL.replace("    on_changes: {back_to: build, max_rounds: 3, then: owner}\n", "");
    assert!(err(&t).starts_with("steps[2].on_changes"));
}

#[test]
fn a_coder_step_may_name_its_tools_model_and_a_malformed_one_is_refused() {
    let coder = FULL.replace("kind: subagent, profile: implementer", "kind: coder, profile: claude-edit");
    let with = |m: &str| coder.replace("kind: coder, profile: claude-edit}", &format!("kind: coder, profile: claude-edit}}\n    model: \"{m}\""));
    let d = Definition::parse(&with("sonnet"), "full", &known).unwrap();
    assert_eq!(d.steps[1].model.as_deref(), Some("sonnet"));
    Definition::parse(&with("claude-opus-9.9"), "full", &known).unwrap();
    for bad in ["--x", "a b", "-p", ""] {
        let e = err(&with(bad));
        assert!(e.starts_with("steps[1].model: ") && e.contains("is not a model name of a coding agent"), "{bad:?}: {e}");
    }
    assert!(err(&with("p::m")).contains("is a model ref of KAgent's providers"));
}
