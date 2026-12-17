//! The stacked report (workflows.md section 13.9): the run's branches in stack order, with the base of each, its commits and what
//! the worker said it checked. Worker text is data: cut, one line, no control characters here, escaped on the page and fenced in
//! the text that a model reads.

use std::sync::Arc;

use super::engine::Engine;
use super::model::{CommitLine, Run, StackEntry, Task};
use super::worktree;
use crate::agent::children::brief::Returned;

/// Tasks with a branch, a task after the tasks it depends on, plan order otherwise.
pub fn stack_order(run: &Run) -> Vec<&Task> {
    let mut out: Vec<&Task> = Vec::new();
    let mut left: Vec<&Task> = run.tasks.iter().filter(|t| t.worktree.is_some()).collect();
    while !left.is_empty() {
        let at = left.iter().position(|t| t.depends_on.iter().all(|d| !left.iter().any(|l| l.id == *d))).unwrap_or(0);
        out.push(left.remove(at));
    }
    out
}

impl Engine {
    /// The entries of the run's stack, read from git now.
    pub(super) async fn build_stack(self: &Arc<Self>, run: &Run) -> Vec<StackEntry> {
        let mut out = Vec::new();
        for (i, t) in stack_order(run).into_iter().enumerate() {
            let tree = t.worktree.clone().expect("a task of the stack");
            let (project, base, branch) = (run.project.clone(), tree.base_sha.clone(), tree.branch.clone());
            let (commits, count) = tokio::task::spawn_blocking(move || worktree::commits(&project, &base, &branch)).await.unwrap_or_default();
            let returned = Returned::parse(t.last_report());
            let present = std::path::Path::new(&tree.path).join(".git").exists();
            out.push(StackEntry {
                order: i as u32 + 1,
                task: t.id.clone(),
                title: worktree::clean_line(&t.title, 200),
                state: t.state.word().to_string(),
                branch: tree.branch.clone(),
                base_branch: tree.base_branch.clone(),
                base_sha: tree.base_sha.clone(),
                base_kind: tree.base_kind.clone(),
                commits: commits.into_iter().map(|(sha, subject)| CommitLine { sha, subject }).collect(),
                commit_count: count,
                worktree: tree.path.clone(),
                worktree_state: if present { "present" } else { "removed" }.into(),
                verified: crate::agent::children::cut(returned.verified.trim(), 600).to_string(),
                not_verified: crate::agent::children::cut(returned.not_verified.trim(), 600).to_string(),
                also_depends: tree.also_depends.clone(),
                engine_checks: super::checks::step::engine_checks(t),
            });
        }
        out
    }
}

/// The text of the stack for the run's report. Words that came from workers are on lines that start with `|`; the commands are
/// printed for the owner and never run.
pub fn text(run: &Run, stack: &[StackEntry]) -> String {
    if stack.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nStack (merge in this order; KAgent never pushes or merges):\n");
    if let Some(b) = &run.base {
        let short: String = b.sha.chars().take(8).collect();
        out.push_str(&format!("Base: branch {} at {short}{}\n", b.branch, if b.dirty { " (the project had uncommitted changes: the tasks started without them)" } else { "" }));
    }
    for e in stack {
        let base: String = e.base_sha.chars().take(8).collect();
        out.push_str(&format!("\n{}. {} on {} (task {}, {}), base {} at {base}, {} commit(s)\n", e.order, e.branch, if e.worktree_state == "present" { "its worktree" } else { "a removed worktree" }, e.task, e.state, e.base_branch, e.commit_count));
        if !e.also_depends.is_empty() {
            out.push_str(&format!("   also depends on {}: not in this branch, merge them first\n", e.also_depends.join(", ")));
        }
        out.push_str(&format!("   push: git push -u origin {}\n   pull request: gh pr create --base {} --head {}\n", e.branch, e.base_branch, e.branch));
        // Words of the worker and of its commits: data. The page shows them as text, and a model reads the whole report fenced.
        // The engine's facts first, on a line of their own: not the worker's words (workflows.md section 16.5).
        match &e.engine_checks {
            Some(c) => {
                let lines: Vec<String> = c.lines.iter().map(|l| format!("{} {}{}", l.name, l.outcome.word(), if l.required { "" } else { " (informational)" })).collect();
                let mut how: Vec<&str> = c.lines.iter().map(|l| l.ran.as_str()).filter(|r| !r.is_empty()).collect();
                how.sort_unstable();
                how.dedup();
                let how = if how.is_empty() { String::new() } else { format!("; {}", how.join(", ")) };
                out.push_str(&format!("   checks run by KAgent on {}: {} of {} passed ({}){how}\n", c.commit.chars().take(8).collect::<String>(), c.passed, c.run, lines.join(", ")));
            }
            None => out.push_str("   checks run by KAgent: none\n"),
        }
        out.push_str(&format!("   | task: {}\n   | checks as reported by the worker: {}\n   | not verified: {}\n", e.title, e.verified.replace('\n', " "), e.not_verified.replace('\n', " ")));
        for c in &e.commits {
            out.push_str(&format!("   | commit {}: {}\n", c.sha.chars().take(8).collect::<String>(), c.subject));
        }
    }
    // Which branches would not merge cleanly (workflows.md section 20): facts, nothing was merged.
    out.push_str(&super::conflict_text::report(&run.conflicts));
    out
}
