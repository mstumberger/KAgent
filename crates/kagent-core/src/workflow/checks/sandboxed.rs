//! The engine's check runner (workflows.md section 23, security work): a check of a project set to "not sandboxed" runs the direct way
//! (section 16.4); a sandboxed one runs through `kagent_core::sandbox::checks` with the grants and the network tick the engine decided,
//! or does not run at all when the sandbox is not available on this machine (`no_sandbox`, fail closed). Never the direct way instead.

use std::ffi::OsString;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::facts::{CheckOutcome, SandboxFacts};
use super::run::{run_captured, CheckRunner, RunOutput, RunSpec};
use crate::sandbox::checks::{self as sbx, CheckJob, StateCache};

pub struct SandboxRunner {
    state: StateCache,
}

impl Default for SandboxRunner {
    fn default() -> Self {
        Self::new(None)
    }
}

impl SandboxRunner {
    /// `search`: where `bwrap` is looked for (`None`: the daemon's `PATH`).
    pub fn new(search: Option<OsString>) -> Self {
        Self { state: StateCache::new(search) }
    }

    /// The sandbox on this machine (cached for a minute): for the page.
    pub async fn state(&self) -> sbx::State {
        self.state.get().await
    }
}

/// Did `bwrap` itself refuse to start (its own words are the whole output)?
fn sandbox_broke(out: &RunOutput) -> Option<String> {
    let text = format!("{}{}", out.head, out.tail);
    let first = text.lines().next().unwrap_or_default();
    (out.outcome == Some(CheckOutcome::Failed) && first.starts_with("bwrap:") && text.lines().count() <= 3).then(|| first.chars().take(300).collect())
}

#[async_trait]
impl CheckRunner for SandboxRunner {
    async fn run(&self, spec: RunSpec, cancel: CancellationToken) -> RunOutput {
        let Some(sb) = spec.sandbox.clone() else {
            return run_captured(&spec.argv, &spec.env, &spec.dir, spec.timeout, cancel).await;
        };
        let state = self.state.get().await;
        if !state.available {
            return RunOutput { outcome: Some(CheckOutcome::NoSandbox), error: format!("the project's checks run in a sandbox and there is none on this machine: {}", state.reason), ..Default::default() };
        }
        let scratch = std::env::temp_dir().join(format!("kagent-check-{}", uuid::Uuid::new_v4().simple()));
        let job = CheckJob { argv: spec.argv.clone(), cwd: spec.dir.clone(), root: sb.root.clone(), grants: sb.grants.clone(), read_only: sb.read_only.clone(), network: sb.network, env: spec.env.clone(), forbidden: sb.forbidden.clone(), timeout: spec.timeout, memory_mb: sbx::MEMORY_MB, tasks_max: sbx::TASKS_MAX, scratch: scratch.clone() };
        let unit = sbx::unit_name();
        let line = match sbx::outer_line(&state, &job, &unit) {
            Ok(l) => l,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&scratch);
                return RunOutput { outcome: Some(CheckOutcome::Error), error: format!("the sandbox could not be prepared: {e}"), ..Default::default() };
            }
        };
        let mut out = run_captured(&line, &sbx::outer_environment(), &spec.dir, spec.timeout, cancel).await;
        if state.scope {
            sbx::stop_scope(&unit).await;
        }
        let _ = std::fs::remove_dir_all(&scratch);
        if let Some(why) = sandbox_broke(&out) {
            out.outcome = Some(CheckOutcome::Error);
            out.error = format!("the sandbox did not start: {why}");
        }
        out.sandbox = Some(SandboxFacts { tool: state.label(), network: sb.network, grants: sb.grants.iter().map(|g| g.to_string_lossy().to_string()).collect() });
        out
    }

    async fn sandbox_state(&self) -> Option<sbx::State> {
        Some(self.state.get().await)
    }
}
