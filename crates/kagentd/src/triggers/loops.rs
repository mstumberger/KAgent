//! No loop by name (triggers.md section 2, rule 10): run triggers that name their source workflows must not start each other in a
//! circle through two or more workflows. A workflow may start itself again (a retry), and a trigger that watches any workflow is no
//! part of this; the chain limit (section 5) ends what both start.

use super::{Source, Trigger};

/// Whether a run that `from` starts is an event `to` can fire on, by the names and folders alone.
fn starts(from: &Trigger, to: &Trigger) -> bool {
    match &to.source {
        Source::Run { workflows, project, .. } => workflows.contains(&from.workflow) && project.as_ref().is_none_or(|p| *p == from.project),
        Source::Github { .. } => false,
    }
}

fn back<'a>(new: &'a Trigger, last: &'a Trigger, others: &[&'a Trigger], seen: &mut Vec<&'a str>, path: &mut Vec<&'a str>) -> bool {
    // A circle of one workflow alone is a retry, not a loop.
    if starts(last, new) && path.iter().any(|w| *w != new.workflow) {
        return true;
    }
    for next in others {
        if !seen.contains(&next.id.as_str()) && starts(last, next) {
            seen.push(&next.id);
            path.push(&next.workflow);
            if back(new, next, others, seen, path) {
                return true;
            }
            path.pop();
        }
    }
    false
}

/// Why `new` may not join `all`: the loop it would close, by the workflows it goes through.
pub(super) fn no_loop(all: &[Trigger], new: &Trigger) -> Result<(), String> {
    let others: Vec<&Trigger> = all.iter().filter(|t| t.id != new.id).collect();
    let mut path = vec![new.workflow.as_str()];
    if !back(new, new, &others, &mut Vec::new(), &mut path) {
        return Ok(());
    }
    path.push(&new.workflow);
    path.dedup();
    Err(format!("source.workflows: this makes a loop of runs that start each other ({}). Take one of these workflows out, or delete the other trigger.", path.join(" -> ")))
}
