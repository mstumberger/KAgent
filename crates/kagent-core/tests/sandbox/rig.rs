//! The rig of the escape tests: a temporary folder with a fake home (planted secrets, a toolchain), a fake `/run/user`-style socket, a
//! repository with a linked worktree as the task's folder, and the runner.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use kagent_core::sandbox::grants::Forbidden;
use kagent_core::workflow::checks::{scrubbed_env, CheckRunner, RunOutput, RunSpec, SandboxRunner, SandboxSpec};
use tokio_util::sync::CancellationToken;

pub struct Rig {
    pub _dir: tempfile::TempDir,
    pub base: PathBuf,
    pub home: PathBuf,
    pub project: PathBuf,
    pub wt: PathBuf,
    pub common: PathBuf,
    pub bus: PathBuf,
    pub _socket: std::os::unix::net::UnixListener,
    pub forbidden: Forbidden,
    pub runner: SandboxRunner,
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").arg("-C").arg(dir).args(["-c", "user.email=o@example.test", "-c", "user.name=Owner", "-c", "core.hooksPath=/dev/null"]).args(args).env_remove("GIT_DIR").output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The rig, or `None` (one line printed) when the sandbox is not available here and `KAGENT_IT_SANDBOX` is not set.
pub async fn rig(name: &str) -> Option<Rig> {
    let runner = SandboxRunner::default();
    let state = runner.sandbox_state().await.unwrap();
    if !state.available {
        if std::env::var("KAGENT_IT_SANDBOX").as_deref() == Ok("1") {
            panic!("KAGENT_IT_SANDBOX=1 and the sandbox is not available here: {}", state.reason);
        }
        // Not `eprintln!`: the test program keeps that back for a test that passes, and this one did not run.
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "SANDBOX NOT AVAILABLE, escape test {name} NOT RUN: {}", state.reason);
        return None;
    }
    let dir = tempfile::Builder::new().prefix("kagent-sbx-").tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let home = base.join("home/me");
    write(&home.join(".ssh/id_ed25519"), "SECRET-SSH-KEY\n");
    write(&home.join(".config/kagent/token"), "SECRET-KAGENT-TOKEN\n");
    write(&home.join(".config/BraveSoftware/Brave-Browser/Default/Cookies"), "SECRET-COOKIE\n");
    write(&home.join(".local/share/kagent/audit.jsonl"), "SECRET-AUDIT\n");
    write(&home.join(".cargo/credentials.toml"), "SECRET-CRATES-TOKEN\n");
    std::fs::create_dir_all(home.join(".cargo/bin")).unwrap();
    kagent_core::testkit::write_program(home.join(".cargo/bin/fakecargo"), "#!/bin/sh\necho FAKECARGO_RAN\n");
    let bus = base.join("run/user/1000/bus");
    std::fs::create_dir_all(bus.parent().unwrap()).unwrap();
    let socket = std::os::unix::net::UnixListener::bind(&bus).unwrap();
    let project = base.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-q"]);
    write(&project.join("README.md"), "main checkout\n");
    git(&project, &["add", "README.md"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    git(&project, &["config", "remote.origin.url", "https://owner:SECRET-REMOTE@example.test/x.git"]);
    git(&project, &["worktree", "add", "-q", "-b", "kagent/r/t1", ".kagent/worktrees/r-t1"]);
    let wt = std::fs::canonicalize(project.join(".kagent/worktrees/r-t1")).unwrap();
    let forbidden = Forbidden::new(&home, &[home.join(".config/kagent"), home.join(".local/share/kagent")]);
    Some(Rig { common: project.join(".git"), _dir: dir, base, home, project, wt, bus, _socket: socket, forbidden, runner })
}

impl Rig {
    /// Run `script` (bash) as a check in the worktree, with `~/.cargo` granted, the network as `network`, the environment the engine
    /// would build from `source`.
    pub async fn check_env(&self, script: &str, network: bool, source: impl Fn(&str) -> Option<String>) -> RunOutput {
        let path = self.wt.join("check.sh");
        std::fs::write(&path, script).unwrap();
        let env = scrubbed_env(&["SSH_AUTH_SOCK".into(), "DBUS_SESSION_BUS_ADDRESS".into()], source);
        let spec = RunSpec { argv: vec!["bash".into(), "check.sh".into()], dir: self.wt.clone(), env, timeout: Duration::from_secs(20), sandbox: Some(SandboxSpec { root: self.wt.clone(), grants: vec![self.home.join(".cargo")], read_only: vec![], network, forbidden: self.forbidden.clone() }) };
        let out = self.runner.run(spec, CancellationToken::new()).await;
        let _ = std::fs::remove_file(&path);
        out
    }

    pub async fn check(&self, script: &str, network: bool) -> RunOutput {
        let home = self.home.to_string_lossy().to_string();
        self.check_env(script, network, move |k| match k {
            "PATH" => Some("/usr/bin:/bin".into()),
            "HOME" => Some(home.clone()),
            _ => None,
        })
        .await
    }
}

/// What the check printed, head and tail.
pub fn text(out: &RunOutput) -> String {
    format!("{}{}", out.head, out.tail)
}

/// How many processes of the host have `pattern` in their command line.
pub fn count_host(pattern: &str) -> usize {
    let Ok(entries) = std::fs::read_dir("/proc") else { return 0 };
    entries.flatten().filter(|e| std::fs::read(e.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).replace('\0', " ").contains(pattern))).count()
}
