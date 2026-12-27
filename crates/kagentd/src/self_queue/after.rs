//! The second check of a self build (factory.md section 10.8, security work): when its run ends, the files of its real diff against the
//! safety paths, and the owner's branches and checkout against the snapshot taken at the go. Whatever is found is said FIRST on the ticket
//! and marks it `security`; nothing is undone.

use std::sync::Arc;

use chrono::Utc;
use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::Run;
use tokio::sync::broadcast;

use super::bar::{git, snapshot};
use super::store::Guard;
use super::SelfQueue;
use crate::tickets::desk::brief::{safety_paths, SECURITY_LABEL};
use crate::tickets::desk::store::AfterBuild;
use crate::tickets::{By, Kind, Update};

/// What differs between the snapshot of the go and the owner's repository now.
pub fn compare(before: &Guard, now: &Guard) -> Vec<String> {
    let mut out = Vec::new();
    for (name, sha) in &before.refs {
        match now.refs.get(name) {
            None => out.push(format!("{name} is gone")),
            Some(s) if s != sha => out.push(format!("{name} moved")),
            _ => {}
        }
    }
    for name in now.refs.keys().filter(|n| !before.refs.contains_key(*n)) {
        out.push(format!("{name} is new"));
    }
    if before.head != now.head {
        out.push(format!("the checkout's HEAD is now {} (was {})", now.head, before.head));
    }
    if before.status != now.status {
        out.push("the checkout's files changed (git status differs)".into());
    }
    out
}

/// The files the run's branches changed against their bases.
pub fn diff_files(run: &Run) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for tree in run.tasks.iter().filter_map(|t| t.worktree.as_ref()) {
        let listed = git(&run.project, &["diff", "--name-only", "--no-ext-diff", "--no-textconv", &tree.base_sha, &format!("refs/heads/{}", tree.branch), "--"]).unwrap_or_default();
        for f in listed.lines().filter(|l| !l.is_empty()) {
            if !files.iter().any(|x| x == f) {
                files.push(f.to_string());
            }
        }
    }
    files
}

impl SelfQueue {
    /// A run changed: the check, once, when it is a self build that ended.
    pub fn run_changed(&self, run: &Run) {
        if !run.state.is_final() || run.self_branch.is_none() || !crate::tickets::desk::go::is_build(run) {
            return;
        }
        let Some(key) = run.ticket.clone() else { return };
        let Ok(t) = self.tickets.get(&key) else { return };
        if t.kind != Some(Kind::SelfWork) {
            return;
        }
        match self.files.mark_checked(&run.id) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => return tracing::warn!(run = %run.id, "the check after the build was not noted: {e}"),
        }
        let paths = safety_paths(&diff_files(run).join("\n"));
        let outside = match self.files.guard(&key) {
            Some(g) => compare(&g, &snapshot(&g.project)),
            None => vec!["the snapshot of the go is missing: the owner's branches could not be compared".into()],
        };
        let mut e = self.desk.entry(&key);
        let plan_named = !paths.is_empty() && paths.iter().all(|p| e.security_paths.iter().any(|s| s.ends_with(p.as_str()) || p.ends_with(s.as_str())));
        let mut first: Vec<String> = Vec::new();
        if !outside.is_empty() {
            first.push(format!("Security: the build changed your checkout or branches ({}): KAgent did not undo it; look before anything else.", outside.join("; ")));
        }
        if !paths.is_empty() {
            let how = if plan_named { "as its plan said" } else { "although its plan named none" };
            first.push(format!("Security: this build changed the safety of the system ({}) {how}: read these files first.", paths.join(", ")));
        }
        let found = !first.is_empty();
        e.after_build = Some(AfterBuild { run: run.id.clone(), paths: paths.clone(), outside: outside.clone(), plan_named, at: Utc::now() });
        if found {
            e.security = true;
            for p in &paths {
                if !e.security_paths.contains(p) {
                    e.security_paths.push(p.clone());
                }
            }
        }
        let note = if found { first.join(" ") } else { "Checked after the build: no safety file changed, and your branches and checkout are as they were.".to_string() };
        if let Err(err) = self.desk.save(&mut e, None) {
            tracing::warn!(key, "the check after the build was not saved: {}", err.message());
        }
        let mut update = Update { note: Some(note), ..Default::default() };
        if found && !t.labels.iter().any(|l| l == SECURITY_LABEL) {
            let mut labels = t.labels.clone();
            labels.push(SECURITY_LABEL.into());
            update.labels = Some(labels);
        }
        if let Err(err) = self.tickets.update(&key, update, By::Agent) {
            tracing::warn!(key, "the note of the check after the build was not written: {}", err.message());
        }
    }

    /// Follow the runs: once now (a build that ended while the daemon was stopped), then on every `runUpdated`.
    pub fn follow(self: &Arc<Self>, mut events: broadcast::Receiver<AgentEvent>) {
        let me = self.clone();
        tokio::spawn(async move {
            // Each check under the desk's lock: it writes the ticket's desk state, which the desk writes too when the build ends.
            async fn check(me: &SelfQueue, run: &Run) {
                let _desk = me.desk.hold_state().await;
                me.run_changed(run);
            }
            async fn all(me: &SelfQueue) {
                if let Some(engine) = me.engine.get() {
                    for run in engine.list(None) {
                        check(me, &run).await;
                    }
                }
            }
            all(&me).await;
            loop {
                match events.recv().await {
                    Ok(AgentEvent::RunUpdated { run_id, .. }) => {
                        let run = me.engine.get().and_then(|e| e.get(&run_id));
                        if let Some(run) = run {
                            check(&me, &run).await;
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => all(&me).await,
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }
}
