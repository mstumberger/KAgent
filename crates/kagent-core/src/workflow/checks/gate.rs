//! The gate as a check (workflows.md section 16.9, factory.md section 11.5): a check named `gate` runs the repository's own
//! `scripts/gate.sh`. A project without the script has no gate; the gate's line per step is recorded as facts; and a run of the
//! desk's build is judged by what its gate said.

use std::path::{Path, PathBuf};

use super::{CheckCommand, CheckOutcome};
use crate::workflow::{Run, TaskState};

/// The reserved name of the gate check.
pub const GATE: &str = "gate";
/// The marker every line of the gate's report begins with.
const MARK: &str = "[gate] ";
const MAX_LINES: usize = 24;
const MAX_LINE_CHARS: usize = 200;

pub fn is_gate(c: &CheckCommand) -> bool {
    c.name == GATE
}

/// The script a gate command runs: `argv[0]` when it names a path, else the first later argument that ends in `.sh`.
fn script_of(c: &CheckCommand) -> Option<&str> {
    c.argv.iter().enumerate().find(|(i, a)| (*i == 0 && a.contains('/')) || (*i > 0 && a.ends_with(".sh") && !a.starts_with('-'))).map(|(_, a)| a.as_str())
}

/// Is this check the gate of a project that has none: its script does not exist in `dir`? Absolute paths are looked at as they are.
pub fn absent(c: &CheckCommand, dir: &Path) -> bool {
    if !is_gate(c) {
        return false;
    }
    let Some(script) = script_of(c) else { return false };
    let path: PathBuf = if Path::new(script).is_absolute() { script.into() } else { dir.join(script) };
    !path.is_file()
}

/// The gate's own lines of an output (head, then tail; the same line once), as facts: at most 24 of 200 characters, no control character.
pub fn lines_of(head: &str, tail: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in head.lines().chain(tail.lines()) {
        let line = line.trim_end();
        if !line.starts_with(MARK) {
            continue;
        }
        let clean: String = line.chars().filter(|c| !c.is_control()).take(MAX_LINE_CHARS).collect();
        if !out.contains(&clean) {
            out.push(clean);
        }
        if out.len() >= MAX_LINES {
            break;
        }
    }
    out
}

/// What the gate said about a whole run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Every task's last round has a gate that passed.
    Passed { steps: usize },
    /// The definition has no gate, or no task has a result of it, or the project has none.
    NoGate,
    /// A gate result that is not a pass: the task and the reason, in the engine's words.
    Failed(String),
}

/// The verdict of `run` from the last round of each task that is not dropped.
pub fn verdict(run: &Run) -> Verdict {
    if !run.definition.checks.iter().any(is_gate) {
        return Verdict::NoGate;
    }
    let mut passed = 0;
    let mut steps = 0;
    for t in run.tasks.iter().filter(|t| t.state != TaskState::Dropped) {
        let Some(g) = t.rounds.last().and_then(|r| r.checks.iter().find(|c| c.name == GATE)) else { continue };
        match g.outcome {
            CheckOutcome::Passed => {
                passed += 1;
                steps = steps.max(g.lines.iter().filter(|l| !l.contains("PASSED") && !l.contains("FAILED")).count());
            }
            CheckOutcome::NoGate => {}
            CheckOutcome::Failed => return Verdict::Failed(format!("task {}: the gate failed: {}", t.id, g.status_words())),
            _ => return Verdict::Failed(format!("task {}: the gate {}", t.id, g.status_words())),
        }
    }
    if passed == 0 {
        Verdict::NoGate
    } else {
        Verdict::Passed { steps }
    }
}

/// `the gate passed (9 steps)`, `no gate`, `the gate did not pass: ...`.
pub fn words(v: &Verdict) -> String {
    match v {
        Verdict::Passed { steps } if *steps > 0 => format!("the gate passed ({steps} steps)"),
        Verdict::Passed { .. } => "the gate passed".into(),
        Verdict::NoGate => "no gate".into(),
        Verdict::Failed(why) => format!("the gate did not pass: {why}"),
    }
}

/// The gate's lines of the last round of the run's tasks, for the ticket's note (at most 24).
pub fn lines_of_run(run: &Run) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in &run.tasks {
        if let Some(g) = t.rounds.last().and_then(|r| r.checks.iter().find(|c| c.name == GATE)) {
            for l in &g.lines {
                if !out.contains(l) && out.len() < MAX_LINES {
                    out.push(l.clone());
                }
            }
        }
    }
    out
}
