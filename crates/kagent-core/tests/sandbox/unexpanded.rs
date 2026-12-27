//! A worker's command inside the systemd scope is the command it asked for (training.md, the rule under Mechanisms): `systemd-run`
//! expands `$` by default, KAgent turns that off. Through the real path a worker's command takes (`WorkerBox::run` and the `shell` tool,
//! the real `bwrap` and `systemd-run --user --scope` of this machine). Where the sandbox or the user systemd is missing: one NOT RUN line.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::sandbox::worker::{Commands, StateSource, WorkerBox, CURRENT};
use kagent_core::tool::{Tool, ToolContext};
use kagent_core::tools::shell::Shell;
use kagent_core::workflow::checks::{CheckRunner, SandboxRunner};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::rig::{rig, Rig};

/// The worker's box of the rig, or `None` (one line printed) when the sandbox has no systemd scope here.
async fn scoped_box(r: &Rig) -> Option<WorkerBox> {
    let runner = Arc::new(SandboxRunner::default());
    if !runner.sandbox_state().await.unwrap().scope {
        eprintln!("NOT RUN: no user systemd (the sandbox has no systemd scope here)");
        return None;
    }
    let state: StateSource = Arc::new(move || {
        let r = runner.clone();
        Box::pin(async move { r.sandbox_state().await.expect("the sandbox runner has a state") })
    });
    Some(WorkerBox { root: r.wt.clone(), project: r.project.clone(), commands: Commands::Sandboxed { grants: Vec::new(), network: false }, coder_files: false, forbidden: r.forbidden.clone(), state, missing: None, protected: None })
}

#[tokio::test]
async fn a_workers_argument_with_dollars_arrives_as_it_was_given() {
    let Some(r) = rig("unexpanded-argument").await else { return };
    let Some(wbox) = scoped_box(&r).await else { return };
    let text = "${PATH}-$$-$HOME-$f-$1";
    let out = wbox.run(vec!["printf".into(), "%s".into(), text.into()], None, Duration::from_secs(20), &CancellationToken::new()).await.unwrap();
    assert_eq!((out.code, out.stdout.as_str()), (Some(0), text), "{}", out.stderr);
}

#[tokio::test]
async fn a_workers_shell_line_sees_its_own_variables() {
    let Some(r) = rig("unexpanded-shell").await else { return };
    let Some(wbox) = scoped_box(&r).await else { return };
    let ctx = ToolContext::standalone(Duration::from_secs(20), 64_000);
    let out = CURRENT.scope(Some(wbox.clone()), Shell::new().call(json!({"command": "f=ok; echo \"$f\" \"${f}\""}), ctx)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    // systemd-run would have put its own (empty) value in place of `${f}` before bash saw the line.
    assert_eq!(out.content.trim(), "ok ok", "the shell inside set and read $f: {}", out.content);
}
