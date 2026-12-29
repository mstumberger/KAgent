//! The box of a workflow worker (workflows.md section 29, security work). The engine gives each worker's session one when it starts it:
//! the task's folder, the project's policy as it was then, the deny list, and a way to read the sandbox's state. The dispatch of a call
//! scopes it as the task-local `CURRENT` around the tool, so the `shell` tool runs a sandboxed worker's command through the check
//! sandbox's own command line (`checks::bwrap_line`, section 23.3) and the file tools confine the worker (`confine.rs`). A sandboxed
//! command never runs unsandboxed: no sandbox on the machine is a refusal, told to the engine once per run.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::checks::{self, CheckJob, State};
use super::grants::{recheck, Forbidden};
use super::Output;
use crate::workflow::protect::Source;
use crate::workflow::protect_walk;

/// Reads the sandbox's state when a command needs it (the engine's check runner: probed at most once a minute).
pub type StateSource = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = State> + Send>> + Send + Sync>;
/// Told the reason when a command was refused because there is no sandbox (the engine records it once on the run).
pub type Missing = Arc<dyn Fn(&str) + Send + Sync>;

/// How a worker's commands run: the project's policy (section 29.3) when the worker started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Commands {
    /// In the sandbox: the owner's grants (canonical, checked again before each command) and `workerNetwork`.
    Sandboxed { grants: Vec<PathBuf>, network: bool },
    /// As the owner's user, as before (the owner set the project to "not sandboxed").
    Unsandboxed,
}

#[derive(Clone)]
pub struct WorkerBox {
    /// The task's folder (the worktree, else the project), canonical.
    pub root: PathBuf,
    /// The project folder (canonical): a grant inside it is refused.
    pub project: PathBuf,
    pub commands: Commands,
    /// The project's coding agents run in the files-only box (section 29.7).
    pub coder_files: bool,
    pub forbidden: Forbidden,
    pub state: StateSource,
    pub missing: Option<Missing>,
    /// The run's protected patterns, read before each command (section 31.4); `None`: a box outside a run, nothing is protected.
    pub protected: Option<Source>,
}

impl std::fmt::Debug for WorkerBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerBox").field("root", &self.root).field("commands", &self.commands).field("coder_files", &self.coder_files).finish()
    }
}

tokio::task_local! {
    /// The box of the worker whose call runs now (none: not a workflow worker).
    pub static CURRENT: Option<WorkerBox>;
}

/// The words of a refusal for a missing sandbox (section 29.5).
pub fn no_sandbox(reason: &str) -> String {
    format!("not executed: this project's workers run their commands in a sandbox and there is none on this machine: {reason}. The owner installs bubblewrap, or sets the project to Not sandboxed on Settings -> Workflows -> Sandbox")
}

impl WorkerBox {
    /// The box of the call that runs now.
    pub fn current() -> Option<WorkerBox> {
        CURRENT.try_with(|b| b.clone()).ok().flatten()
    }

    pub fn sandboxed(&self) -> bool {
        matches!(self.commands, Commands::Sandboxed { .. })
    }

    /// What a sandboxed worker's `shell` call may never do, refused before a card (section 29.4).
    pub fn refusal(&self, tool: &str, input: &Value) -> Option<String> {
        if tool != "shell" || !self.sandboxed() {
            return None;
        }
        if input.get("sudo").and_then(Value::as_bool) == Some(true) {
            return Some("not executed: a worker of a sandboxed project never runs a root command".into());
        }
        if input.get("background").and_then(Value::as_bool) == Some(true) {
            return Some("not executed: background commands do not run in the sandbox: run it in the foreground, at most 120 s".into());
        }
        None
    }

    /// The reason there is no sandbox now, or `None` when there is one (or the commands are not sandboxed). Told to the engine.
    pub async fn missing_now(&self) -> Option<String> {
        if !self.sandboxed() {
            return None;
        }
        let state = (self.state)().await;
        if state.available {
            return None;
        }
        if let Some(tell) = &self.missing {
            tell(&state.reason);
        }
        Some(state.reason)
    }

    /// The protected paths in `root` to bind read-only. `Err`: they cannot be read, so nothing runs.
    pub async fn read_only(&self, root: &std::path::Path) -> Result<Vec<PathBuf>, String> {
        let Some(source) = &self.protected else { return Ok(Vec::new()) };
        let refused = |why: String| format!("not executed: the protected paths of this run cannot be read: {why}");
        let patterns = source().ok_or_else(|| refused("the run is gone".into()))?;
        let root = root.to_path_buf();
        tokio::task::spawn_blocking(move || protect_walk::binds(&root, &patterns)).await.unwrap_or_else(|e| Err(e.to_string())).map_err(refused)
    }

    /// Run `argv` in the worker's sandbox, in `cwd` (inside the task's folder), for at most `timeout`, ended by `cancel`. `Err` is a
    /// refusal: nothing ran.
    pub async fn run(&self, argv: Vec<String>, cwd: Option<&str>, timeout: Duration, cancel: &CancellationToken) -> Result<Output, String> {
        let Commands::Sandboxed { grants, network } = &self.commands else { return Err("not executed: the project's workers are not sandboxed".into()) };
        let state = (self.state)().await;
        if !state.available {
            if let Some(tell) = &self.missing {
                tell(&state.reason);
            }
            return Err(no_sandbox(&state.reason));
        }
        let mut now = Vec::new();
        for g in grants {
            now.push(recheck(g, Some(&self.project), &self.forbidden).map_err(|e| format!("not executed: {e}"))?);
        }
        let root = self.root.to_string_lossy().to_string();
        let dir = crate::workflow::checks::confined(&root, cwd.filter(|c| !c.trim().is_empty())).map_err(|e| format!("not executed: {e}"))?;
        let read_only = self.read_only(&self.root).await?;
        let env = crate::workflow::checks::scrubbed_env(&[], |k| std::env::var(k).ok());
        let scratch = std::env::temp_dir().join(format!("kagent-worker-{}", uuid::Uuid::new_v4().simple()));
        let job = CheckJob { argv, cwd: dir, root: self.root.clone(), grants: now, read_only, network: *network, env, forbidden: self.forbidden.clone(), timeout, memory_mb: checks::MEMORY_MB, tasks_max: checks::TASKS_MAX, scratch: scratch.clone() };
        let unit = format!("kagent-worker-{}", super::short_id());
        let line = checks::outer_line_as(&state, &job, &unit, "KAgent worker command");
        let out = match line {
            Ok(line) => Ok(super::run_argv_until(&line, timeout, state.scope.then_some(unit.as_str()), Some(cancel)).await),
            Err(e) => Err(format!("not executed: the sandbox could not be prepared: {e}")),
        };
        let _ = std::fs::remove_dir_all(&scratch);
        out
    }
}

impl WorkerBox {
    /// A sandboxed worker's `shell` call: root and the background are refused, a line the allow list matched runs as its entry's
    /// argv, any other as `bash -c`, in the sandbox.
    pub async fn shell(&self, command: &str, sudo: bool, background: bool, cwd: Option<String>, ctx: &crate::tool::ToolContext) -> crate::tool::ToolOutput {
        use crate::tool::ToolOutput;
        if let Some(why) = self.refusal("shell", &serde_json::json!({"sudo": sudo, "background": background})) {
            return ToolOutput::error(why);
        }
        let argv = crate::allowlist::ListedRun::current(command).map_or_else(|| vec!["bash".to_string(), "-c".into(), command.to_string()], |run| run.argv);
        match self.run(argv, cwd.as_deref(), ctx.timeout, &ctx.cancel).await {
            Ok(out) => match render(&out) {
                (text, true) => ToolOutput::ok(text),
                (text, false) => ToolOutput::error(text),
            },
            Err(why) => ToolOutput::error(why),
        }
    }
}

/// What a worker's command printed, as the shell tool shows it; a `bwrap` that did not start says so.
pub fn render(out: &Output) -> (String, bool) {
    if let Some(why) = out.broken.as_ref().filter(|_| out.code != Some(0) && out.stdout.trim().is_empty()) {
        return (format!("the sandbox did not start: {why}"), false);
    }
    let r = crate::tools::exec::ExecResult { code: out.code, stdout: out.stdout.clone(), stderr: out.stderr.clone(), timed_out: out.timed_out, ..Default::default() };
    (r.render(), r.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn a_box(commands: Commands) -> WorkerBox {
        let state: StateSource = Arc::new(|| Box::pin(async { State::unavailable("bubblewrap (bwrap) is not installed") }));
        WorkerBox { root: "/w".into(), project: "/p".into(), commands, coder_files: false, forbidden: Forbidden::new(std::path::Path::new("/home/me"), &[]), state, missing: None, protected: None }
    }

    #[test]
    fn a_sandboxed_worker_never_runs_root_or_background_commands() {
        let b = a_box(Commands::Sandboxed { grants: vec![], network: false });
        assert!(b.refusal("shell", &json!({"command": "ls", "sudo": true})).unwrap().contains("never runs a root command"));
        assert!(b.refusal("shell", &json!({"command": "ls", "background": true})).unwrap().contains("background"));
        assert!(b.refusal("shell", &json!({"command": "ls"})).is_none());
        assert!(b.refusal("read_file", &json!({"sudo": true})).is_none(), "only the shell");
        let open = a_box(Commands::Unsandboxed);
        assert!(open.refusal("shell", &json!({"command": "ls", "sudo": true})).is_none(), "a project set to not sandboxed stays as it is");
    }

    #[tokio::test]
    async fn no_sandbox_is_a_refusal_told_once_to_the_engine() {
        let told = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let mut b = a_box(Commands::Sandboxed { grants: vec![], network: false });
        let t = told.clone();
        b.missing = Some(Arc::new(move |why: &str| t.lock().unwrap().push(why.to_string())));
        let err = b.run(vec!["true".into()], None, Duration::from_secs(5), &CancellationToken::new()).await.unwrap_err();
        assert!(err.starts_with("not executed: this project's workers run their commands in a sandbox") && err.contains("not installed"), "{err}");
        assert_eq!(told.lock().unwrap().as_slice(), ["bubblewrap (bwrap) is not installed"]);
        assert_eq!(a_box(Commands::Unsandboxed).missing_now().await, None);
    }
}
