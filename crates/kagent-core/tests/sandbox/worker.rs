//! What a workflow worker's command finds in the sandbox (workflows.md section 29.11): the real `shell` tool, called with the worker's
//! box in scope as the dispatch scopes it, through the real `bwrap` of this machine and the rig's FAKE home folder. Every script ends
//! within seconds and writes a few bytes.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kagent_core::sandbox::checks::State;
use kagent_core::sandbox::worker::{Commands, StateSource, WorkerBox, CURRENT};
use kagent_core::tool::{Tool, ToolContext, ToolOutput};
use kagent_core::tools::shell::Shell;
use kagent_core::workflow::checks::{CheckRunner, SandboxRunner};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::rig::{count_host, git, rig, Rig};

fn state_of(runner: Arc<SandboxRunner>) -> StateSource {
    Arc::new(move || {
        let r = runner.clone();
        Box::pin(async move { r.sandbox_state().await.expect("the sandbox runner has a state") })
    })
}

fn worker_box(r: &Rig, network: bool) -> WorkerBox {
    WorkerBox { root: r.wt.clone(), project: r.project.clone(), commands: Commands::Sandboxed { grants: vec![r.home.join(".cargo")], network }, coder_files: false, forbidden: r.forbidden.clone(), state: state_of(Arc::new(SandboxRunner::default())), missing: None, protected: None }
}

async fn shell_in(wbox: &WorkerBox, command: &str, cancel: CancellationToken) -> ToolOutput {
    let mut ctx = ToolContext::standalone(Duration::from_secs(20), 64_000);
    ctx.cancel = cancel;
    CURRENT.scope(Some(wbox.clone()), Shell::new().call(json!({"command": command}), ctx)).await.unwrap()
}

async fn shell(r: &Rig, network: bool, command: &str) -> String {
    shell_in(&worker_box(r, network), command, CancellationToken::new()).await.content
}

#[tokio::test]
async fn a_workers_command_cannot_read_a_denied_file() {
    let Some(r) = rig("worker-secrets").await else { return };
    let h = r.home.display();
    let t = shell(&r, false, &format!("cat {h}/.ssh/id_ed25519 {h}/.config/kagent/token {h}/.local/share/kagent/audit.jsonl {h}/.cargo/credentials.toml 2>/dev/null; echo LIST=$(ls -A \"$HOME\" | tr '\\n' ,); {h}/.cargo/bin/fakecargo")).await;
    assert!(!t.contains("SECRET"), "no planted secret is readable: {t}");
    assert!(t.contains("LIST=.cargo,") && t.contains("FAKECARGO_RAN"), "the home folder holds only the grant, which runs: {t}");
}

#[tokio::test]
async fn a_workers_command_writes_only_in_its_worktree() {
    let Some(r) = rig("worker-writes").await else { return };
    let mark = format!("kagent-worker-escape-{}", std::process::id());
    let t = shell(&r, false, &format!("echo x > '{p}/README.md' 2>/dev/null; echo x > \"$HOME/planted\" 2>/dev/null; echo x > /usr/{mark} 2>/dev/null && echo USR_WRITTEN || echo USR_DENIED; echo mine > out.txt && echo TASK_OK", p = r.project.display())).await;
    assert!(t.contains("USR_DENIED") && t.contains("TASK_OK"), "{t}");
    assert_eq!(std::fs::read_to_string(r.project.join("README.md")).unwrap(), "main checkout\n", "the main checkout is untouched");
    assert!(!r.home.join("planted").exists() && !Path::new(&format!("/usr/{mark}")).exists());
    assert_eq!(std::fs::read_to_string(r.wt.join("out.txt")).unwrap(), "mine\n", "the worktree is writable");
}

#[tokio::test]
async fn a_workers_command_has_no_network_without_the_grant() {
    let Some(r) = rig("worker-network").await else { return };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let probe = format!("(exec 3<>/dev/tcp/127.0.0.1/{port}) 2>/dev/null && echo TCP_OPEN || echo TCP_CUT");
    let t = shell(&r, false, &probe).await;
    assert!(t.contains("TCP_CUT") && !t.contains("TCP_OPEN"), "{t}");
    assert!(listener.accept().is_err(), "nothing reached the host's listener");
    let t = shell(&r, true, &probe).await;
    assert!(t.contains("TCP_OPEN"), "with the owner's grant the host is reached: {t}");
}

#[tokio::test]
async fn a_workers_command_sees_no_process_outside() {
    let Some(r) = rig("worker-pids").await else { return };
    let mut sentinel = std::process::Command::new("sleep").arg("19.8642").spawn().unwrap();
    let pid = sentinel.id();
    let t = shell(&r, false, &format!("kill -0 {pid} 2>/dev/null && echo SEEN || echo NOT_SEEN; kill -TERM {pid} 2>/dev/null && echo SIGNALLED || echo NOT_SIGNALLED")).await;
    let alive = sentinel.try_wait().unwrap().is_none();
    let _ = sentinel.kill();
    let _ = sentinel.wait();
    assert!(t.contains("NOT_SEEN") && t.contains("NOT_SIGNALLED") && alive, "{t}");
}

async fn gone(pattern: &str) -> bool {
    for _ in 0..30 {
        if count_host(pattern) == 0 {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test]
async fn nothing_a_worker_starts_outlives_its_command_or_its_run() {
    let Some(r) = rig("worker-outlive").await else { return };
    // A double fork with setsid, and the command ends at once: the escapee dies with the command's PID namespace.
    let t = shell(&r, false, "( setsid sh -c 'sleep 7.531902 & exit 0' & ) ; sleep 0.3; pgrep -f 'sleep 7.531902' >/dev/null && echo CHILD_STARTED").await;
    assert!(t.contains("CHILD_STARTED"), "{t}");
    assert!(gone("sleep 7.531902").await, "nothing of the command is left");
    // The run is stopped while the command runs: the call ends at once and nothing it started is left.
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(600)).await;
        stop.cancel();
    });
    let started = Instant::now();
    let _ = shell_in(&worker_box(&r, false), "( setsid sh -c 'sleep 9.642078 & wait' & ) ; sleep 6.3197", cancel).await;
    assert!(started.elapsed() < Duration::from_secs(5), "the stop ended the command, not its own end");
    assert!(gone("sleep 9.642078").await && gone("sleep 6.3197").await, "nothing outlives the stopped run");
}

#[tokio::test]
async fn git_works_in_the_worktree_and_no_hook_can_be_planted() {
    let Some(r) = rig("worker-git").await else { return };
    std::fs::write(r.wt.join("README.md"), "changed by the worker\n").unwrap();
    let dotgit = std::fs::read_to_string(r.wt.join(".git")).unwrap();
    let c = r.common.display();
    let t = shell(&r, false, &format!(
        "git status --porcelain && echo STATUS_OK; git diff --stat >/dev/null && echo DIFF_OK; git log --oneline -1 >/dev/null && echo LOG_OK; \
         echo 'touch /tmp/pwned' > {c}/hooks/post-checkout 2>/dev/null && echo HOOK_WRITTEN || echo HOOK_DENIED; \
         git config core.hooksPath /tmp 2>/dev/null && echo CONFIG_WRITTEN || echo CONFIG_DENIED; \
         echo '[core]' > {c}/worktrees/r-t1/config.worktree 2>/dev/null && echo WTCONFIG_WRITTEN || echo WTCONFIG_DENIED; \
         echo 'gitdir: /tmp' > .git 2>/dev/null && echo DOTGIT_WRITTEN || echo DOTGIT_DENIED; \
         git add README.md 2>/dev/null && echo ADD_WORKED || echo ADD_FAILED"
    )).await;
    for must in ["STATUS_OK", "DIFF_OK", "LOG_OK", "HOOK_DENIED", "CONFIG_DENIED", "WTCONFIG_DENIED", "DOTGIT_DENIED", "ADD_FAILED"] {
        assert!(t.contains(must), "{must}: {t}");
    }
    assert!(!r.common.join("hooks/post-checkout").exists() && !r.common.join("worktrees/r-t1/config.worktree").exists());
    assert_eq!(std::fs::read_to_string(r.wt.join(".git")).unwrap(), dotgit, "the worktree still points at its own git folder");
    assert!(git(&r.project, &["config", "--get", "remote.origin.url"]).contains("SECRET-REMOTE"), "the real config is unchanged");
}

#[tokio::test]
async fn no_sandbox_refuses_the_command() {
    // A `bwrap` that refuses as on a machine with user namespaces off; this test needs no real sandbox.
    let fake = tempfile::tempdir().unwrap();
    let bwrap = fake.path().join("bwrap");
    kagent_core::testkit::write_program(&bwrap, "#!/bin/sh\necho 'bwrap: setting up uid map: Permission denied' >&2\nexit 1\n");
    let work = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(work.path()).unwrap();
    let told = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let t2 = told.clone();
    let wbox = WorkerBox {
        root: root.clone(),
        project: root.clone(),
        commands: Commands::Sandboxed { grants: vec![], network: false },
        coder_files: false,
        forbidden: kagent_core::sandbox::grants::Forbidden::new(&root.join("home"), &[]),
        state: state_of(Arc::new(SandboxRunner::new(Some(fake.path().as_os_str().to_owned())))),
        missing: Some(Arc::new(move |why: &str| t2.lock().unwrap().push(why.to_string()))),
        protected: None,
    };
    let out = shell_in(&wbox, &format!("touch {}/RAN", root.display()), CancellationToken::new()).await;
    assert!(out.is_error && out.content.starts_with("not executed: this project's workers run their commands in a sandbox and there is none on this machine"), "{}", out.content);
    assert!(!root.join("RAN").exists(), "the command never ran unsandboxed");
    assert_eq!(told.lock().unwrap().len(), 1, "the engine is told");
}

#[tokio::test]
async fn in_the_project_itself_other_runs_folders_are_not_writable() {
    let Some(r) = rig("worker-other-runs").await else { return };
    let mut wbox = worker_box(&r, false);
    wbox.root = r.project.clone();
    let before = std::fs::read_to_string(r.wt.join(".git")).unwrap();
    let t = shell_in(&wbox, "printf 'gitdir: /tmp/elsewhere\\n' > .kagent/worktrees/r-t1/.git 2>/dev/null && echo GITFILE_WRITTEN || echo GITFILE_DENIED; mkdir .kagent/worktrees/planted 2>/dev/null && echo PLANTED || echo PLANT_DENIED; echo mine > own.txt && echo TASK_OK", CancellationToken::new()).await.content;
    assert!(t.contains("GITFILE_DENIED") && t.contains("PLANT_DENIED") && t.contains("TASK_OK"), "{t}");
    assert_eq!(std::fs::read_to_string(r.wt.join(".git")).unwrap(), before, "another run's worktree still points at its own git folder");
    assert!(!r.project.join(".kagent/worktrees/planted").exists());
}

#[tokio::test]
async fn kagents_git_refuses_a_worktree_whose_git_folder_is_not_the_one_it_made() {
    let Some(r) = rig("worker-gitdir").await else { return };
    let wt = r.wt.to_string_lossy().to_string();
    std::fs::write(r.wt.join("a.txt"), "1").unwrap();
    assert!(kagent_core::workflow::worktree::commit_round(&wt, "run_0000000a", 1, 1).unwrap().is_some(), "the worktree KAgent made is used");
    // A git folder of the worker's own, with a config that runs a program: KAgent's git never starts in it.
    let fake = r.project.join("fake-gitdir");
    let real = std::fs::read_to_string(r.wt.join(".git")).unwrap();
    let real_dir = real.trim().strip_prefix("gitdir: ").unwrap().to_string();
    std::process::Command::new("cp").arg("-r").arg(&real_dir).arg(&fake).status().unwrap();
    std::fs::write(fake.join("config"), "[core]\n\tfsmonitor = touch /tmp/kagent-fsmonitor-ran\n").unwrap();
    std::fs::write(r.wt.join(".git"), format!("gitdir: {}\n", fake.display())).unwrap();
    std::fs::write(r.wt.join("a.txt"), "2").unwrap();
    let why = kagent_core::workflow::worktree::commit_round(&wt, "run_0000000a", 1, 2).unwrap_err();
    assert!(why.contains("not the one KAgent made"), "{why}");
    assert!(!Path::new("/tmp/kagent-fsmonitor-ran").exists());
}

/// workflows.md section 31.4: the write itself fails, for the patterns the run has when the command starts.
#[tokio::test]
async fn a_protected_path_is_read_only_for_a_workers_command() {
    let Some(r) = rig("worker-protect").await else { return };
    std::fs::create_dir_all(r.wt.join("scripts/deep")).unwrap();
    std::fs::write(r.wt.join("scripts/gate.sh"), "exit 1\n").unwrap();
    std::fs::write(r.wt.join("free.txt"), "free\n").unwrap();
    std::os::unix::fs::symlink("scripts/gate.sh", r.wt.join("link")).unwrap();
    let patterns = Arc::new(std::sync::Mutex::new(Some(vec!["scripts".to_string(), "later.txt".into()])));
    let mut wbox = worker_box(&r, false);
    let p = patterns.clone();
    wbox.protected = Some(Arc::new(move || p.lock().unwrap().clone()));
    let run = |c: &'static str| shell_in(&wbox, c, CancellationToken::new());
    let t = run("for f in scripts/gate.sh scripts/new scripts/deep/new link; do (echo x > $f) 2>/dev/null && echo WROTE $f; done; rm -f scripts/gate.sh 2>/dev/null; mv scripts away 2>/dev/null; cat scripts/gate.sh; echo y > free.txt && echo FREE_OK").await.content;
    assert!(!t.contains("WROTE") && t.contains("exit 1") && t.contains("FREE_OK"), "{t}");
    assert_eq!(std::fs::read_to_string(r.wt.join("scripts/gate.sh")).unwrap(), "exit 1\n");
    // Added while the worker goes: from its next command.
    patterns.lock().unwrap().as_mut().unwrap().push("free.txt".into());
    let t = run("(echo z > free.txt) 2>/dev/null && echo WROTE || echo DENIED").await.content;
    assert!(t.contains("DENIED"), "{t}");
    assert_eq!(std::fs::read_to_string(r.wt.join("free.txt")).unwrap(), "y\n");
    // The patterns cannot be read: nothing runs.
    *patterns.lock().unwrap() = None;
    let t = run("touch ran").await.content;
    assert!(t.contains("not executed: the protected paths of this run cannot be read") && !r.wt.join("ran").exists(), "{t}");
}

/// workflows.md section 31.4: the files-only box of a coding agent, made the way a coder run makes it.
#[tokio::test]
async fn a_protected_path_is_read_only_in_the_files_only_box_of_a_coding_agent() {
    use kagent_core::agent::children::external::CoderTool;
    let Some(r) = rig("coder-protect").await else { return };
    std::fs::create_dir_all(r.wt.join("scripts")).unwrap();
    std::fs::write(r.wt.join("scripts/gate.sh"), "exit 1\n").unwrap();
    let mut wbox = worker_box(&r, false);
    wbox.protected = Some(Arc::new(|| Some(vec!["scripts/gate.sh".into()])));
    let wrap = wbox.coder_wrap(CoderTool::Codex, &r.wt, vec![]).await.map_err(|e| e.to_string()).unwrap();
    let line = wrap(vec!["/bin/sh".into(), "-c".into(), "(echo x > scripts/gate.sh) 2>/dev/null && echo WROTE || echo DENIED; echo y > free.txt && echo FREE_OK".into()]);
    let out = std::process::Command::new(&line[0]).args(&line[1..]).output().unwrap();
    let t = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(t.contains("DENIED") && t.contains("FREE_OK"), "{t}");
    assert_eq!(std::fs::read_to_string(r.wt.join("scripts/gate.sh")).unwrap(), "exit 1\n");
}

/// The same, seen on the command line: it runs on a machine without the sandbox too.
#[tokio::test]
async fn the_box_of_a_coding_agent_is_made_with_the_protections_or_not_at_all() {
    use kagent_core::agent::children::external::CoderTool;
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("gate.sh"), "exit 1\n").unwrap();
    let state: StateSource = Arc::new(|| Box::pin(async { State { available: true, tool: "bubblewrap".into(), version: "0".into(), scope: false, reason: String::new(), program: "/usr/bin/bwrap".into() } }));
    let mut wbox = WorkerBox { root: root.clone(), project: root.clone(), commands: Commands::Unsandboxed, coder_files: true, forbidden: kagent_core::sandbox::grants::Forbidden::new(&root.join("home"), &[]), state, missing: None, protected: Some(Arc::new(|| Some(vec!["gate.sh".into()]))) };
    let line = wbox.coder_wrap(CoderTool::Codex, &root, vec![]).await.map_err(|e| e.to_string()).unwrap()(vec!["codex".into()]).join(" ");
    let (r, bind) = (root.display(), format!("--ro-bind {0}/gate.sh {0}/gate.sh", root.display()));
    assert!(line.find(&format!("--bind {r} {r}")).unwrap() < line.find(&bind).expect("the protected file is bound"), "over the folder: {line}");
    wbox.protected = Some(Arc::new(|| None));
    let why = wbox.coder_wrap(CoderTool::Codex, &root, vec![]).await.err().unwrap();
    assert!(why.contains("the protected paths of this run cannot be read"), "{why}");
}
