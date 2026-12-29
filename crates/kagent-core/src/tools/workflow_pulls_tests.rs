//! `workflow_status` with `pull_requests` (pr-readiness.md section 9): it needs a run the session may see, it is refused when the
//! owner has watching off, and it returns only the lines the daemon stored (the closure counts its calls: no other path exists).
//! The visibility of a run is the engine's own `run_for`, tested with the engine.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::workflow::WorkflowAccess;
use super::workflow_pulls::answer;
use crate::tool::ToolOutput;

fn text(o: &ToolOutput) -> String {
    o.content.clone()
}

fn seen(id: &str) -> Option<String> {
    (id == "run_1").then(|| id.to_string())
}

#[test]
fn pull_requests_needs_a_run_the_session_may_see() {
    let access = WorkflowAccess::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    access.set_readiness(Arc::new(move |_| {
        c.fetch_add(1, Ordering::SeqCst);
        Ok(vec!["x".into()])
    }));
    for none in [None, Some(""), Some("  ")] {
        assert!(text(&answer(&access, none, seen)).contains("needs a run"), "{none:?}");
    }
    assert!(text(&answer(&access, Some("run_2"), seen)).contains("no run 'run_2'"), "a run the session may not see is as good as none");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "nothing is read for a run that is not visible");
}

#[test]
fn pull_requests_off_is_refused_at_execution() {
    let access = WorkflowAccess::default();
    assert!(text(&answer(&access, Some("run_1"), seen)).contains("not available"), "not attached");
    access.set_readiness(Arc::new(|_| Err("watching pull requests is off".into())));
    let off = text(&answer(&access, Some("run_1"), seen));
    assert!(off.contains("watching pull requests is off") && off.contains("Settings -> Workflows -> Publishing"), "{off}");
}

#[test]
fn pull_requests_returns_only_the_stored_lines() {
    let access = WorkflowAccess::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    access.set_readiness(Arc::new(move |run| {
        c.fetch_add(1, Ordering::SeqCst);
        Ok(if run == "run_1" { vec!["owner/repo #12 is ready to merge (task T1; read just now)".into(), "owner/repo #13 is blocked: 2 required checks fail. (task T2; read 3 min ago)".into()] } else { vec![] })
    }));
    let out = text(&answer(&access, Some(" run_1 "), seen));
    assert!(out.contains("#12 is ready") && out.contains("#13 is blocked") && out.contains('\n'), "{out}");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one read of the stored lines, nothing else");
    let none = WorkflowAccess::default();
    none.set_readiness(Arc::new(|_| Ok(vec![])));
    assert!(text(&answer(&none, Some("run_1"), seen)).contains("No pull request of run run_1 is watched"));
}
