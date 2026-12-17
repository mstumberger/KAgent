//! H3 (workflows.md section 16.4): how a check runs. A scrubbed environment, the time limit, a cancel, Stop and Stop all kill the
//! whole process group (a child left behind too), and the output is capped. Every command is a harmless script written here.

use std::path::Path;
use std::time::{Duration, Instant};

use kagent_core::workflow::checks::{CheckOutcome, CheckRunner, DirectRunner, RunSpec};
use kagent_core::workflow::{RunState, TaskState};
use tokio_util::sync::CancellationToken;

use super::checks::{approve, chk, script};
use super::rig::*;
use super::worktree::REPORT;

const IMPL: &str = "Implement T1: build it";

fn spec(dir: &Path, body: &str, timeout: u64) -> RunSpec {
    script(dir, "c.sh", body);
    RunSpec { argv: vec!["/bin/sh".into(), dir.join("c.sh").to_string_lossy().to_string()], dir: dir.to_path_buf(), env: vec![("PATH".into(), "/usr/bin:/bin".into())], timeout: Duration::from_secs(timeout), sandbox: None }
}

/// A process that still runs (a zombie has ended).
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|s| s.rsplit_once(')').map(|(_, r)| r.split_whitespace().next().unwrap_or("").to_string())).is_some_and(|state| state != "Z" && state != "X")
}

async fn read_pid(path: &Path) -> u32 {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(pid) = std::fs::read_to_string(path).ok().and_then(|t| t.trim().parse::<u32>().ok()) {
            return pid;
        }
        assert!(Instant::now() < end, "no pid in {}", path.display());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn gone(pid: u32) {
    let end = Instant::now() + Duration::from_secs(5);
    while alive(pid) {
        assert!(Instant::now() < end, "process {pid} outlived its check");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// `sleep` in the background with its pid written down, then `rest`.
fn with_child(dir: &Path, rest: &str) -> String {
    format!("sleep 300 &\necho $! > '{}'\n{rest}", dir.join("child.pid").display())
}

#[tokio::test]
async fn the_time_limit_kills_the_whole_group() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let out = DirectRunner.run(spec(dir.path(), &with_child(dir.path(), "sleep 300"), 1), CancellationToken::new()).await;
    assert_eq!(out.outcome, Some(CheckOutcome::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(10));
    gone(read_pid(&dir.path().join("child.pid")).await).await;
}

#[tokio::test]
async fn a_cancel_kills_the_whole_group() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    let run = tokio::spawn({
        let (s, c) = (spec(dir.path(), &with_child(dir.path(), "sleep 300"), 300), cancel.clone());
        async move { DirectRunner.run(s, c).await }
    });
    let pid = read_pid(&dir.path().join("child.pid")).await;
    cancel.cancel();
    assert_eq!(run.await.unwrap().outcome, Some(CheckOutcome::Cancelled));
    gone(pid).await;
}

#[tokio::test]
async fn a_child_the_command_leaves_behind_dies_with_its_group() {
    let dir = tempfile::tempdir().unwrap();
    let out = DirectRunner.run(spec(dir.path(), &with_child(dir.path(), "echo done; exit 0"), 60), CancellationToken::new()).await;
    assert_eq!((out.outcome, out.exit_code, out.head.trim()), (Some(CheckOutcome::Passed), Some(0), "done"));
    assert!(out.seconds < 10.0, "the end of the command is the end of the check: the child's open pipe is not waited for");
    gone(read_pid(&dir.path().join("child.pid")).await).await;
}

#[tokio::test]
async fn a_flood_of_output_keeps_head_and_tail_only() {
    let dir = tempfile::tempdir().unwrap();
    let out = DirectRunner.run(spec(dir.path(), "echo START\nhead -c 3000000 /dev/zero | tr '\\0' x\necho\necho END >&2\nexit 2", 60), CancellationToken::new()).await;
    assert_eq!((out.outcome, out.exit_code), (Some(CheckOutcome::Failed), Some(2)));
    assert!(out.bytes > 3_000_000 && out.truncated, "{} bytes", out.bytes);
    assert!(out.head.starts_with("START\nxxx") && out.head.len() == 2000);
    assert!(out.tail.ends_with("END\n") && out.tail.len() <= 6000, "{}", &out.tail[out.tail.len().saturating_sub(20)..]);
}

/// stdout and stderr are one pipe, as on a terminal: the output keeps the order the command wrote it, so the last line on stderr
/// (a test runner's "test failed") is the last line of the tail.
#[tokio::test]
async fn stdout_and_stderr_are_one_stream_in_the_order_written() {
    let dir = tempfile::tempdir().unwrap();
    let body = "[ \"$(readlink /proc/$$/fd/1)\" = \"$(readlink /proc/$$/fd/2)\" ] && echo one pipe || echo two pipes\nfor i in 1 2 3; do echo out$i; echo err$i >&2; done";
    let out = DirectRunner.run(spec(dir.path(), body, 60), CancellationToken::new()).await;
    assert_eq!(out.head, "one pipe\nout1\nerr1\nout2\nerr2\nout3\nerr3\n");
}

#[tokio::test]
async fn a_program_that_cannot_start_is_no_pass() {
    let dir = tempfile::tempdir().unwrap();
    let s = RunSpec { argv: vec!["/no/such/program".into()], dir: dir.path().to_path_buf(), env: vec![], timeout: Duration::from_secs(5), sandbox: None };
    let out = DirectRunner.run(s, CancellationToken::new()).await;
    assert_eq!(out.outcome, Some(CheckOutcome::Error));
    assert!(out.error.contains("could not start"));
}

const PROBE: &str = "for v in KAGENT_TOKEN KAGENT_H3_PROBE ANTHROPIC_API_KEY OPENAI_API_KEY SSH_AUTH_SOCK H3_EXTRA_PROBE PATH HOME; do eval \"x=\\${$v-}\"; if [ -n \"$x\" ]; then echo \"$v=seen\"; else echo \"$v=absent\"; fi; done\nenv | cut -d= -f1 | sort | tr '\\n' ' '";

#[tokio::test]
async fn a_check_sees_a_scrubbed_environment_without_the_token_keys_or_kagent_variables() {
    // Fake values in the daemon's (this process's) environment: none of them may reach a check unless listed and allowed.
    for (k, v) in [("KAGENT_TOKEN", "fake-kagent-token"), ("KAGENT_H3_PROBE", "fake"), ("ANTHROPIC_API_KEY", "fake-provider-key"), ("OPENAI_API_KEY", "fake-provider-key"), ("SSH_AUTH_SOCK", "/tmp/fake-agent.sock"), ("H3_EXTRA_PROBE", "extra")] {
        std::env::set_var(k, v);
    }
    let checks = "  - name: plain\n    argv: [sh, probe.sh]\n  - name: with ssh\n    argv: [sh, probe.sh]\n    env: [SSH_AUTH_SOCK, H3_EXTRA_PROBE]\n";
    let w = chk(checks, 3, false).await;
    script(&w.project, "probe.sh", PROBE);
    w.model.script(IMPL, vec![say(REPORT)]);
    w.model.script("Review T1: build it", vec![pass()]);
    let id = w.start("chk", "build it").await.id;
    approve(&w, &id);
    let run = w.until_state(&id, RunState::Done).await;
    let (plain, ssh) = (run.tasks[0].rounds[0].checks[0].output(), run.tasks[0].rounds[0].checks[1].output());
    for line in ["KAGENT_TOKEN=absent", "KAGENT_H3_PROBE=absent", "ANTHROPIC_API_KEY=absent", "OPENAI_API_KEY=absent", "SSH_AUTH_SOCK=absent", "H3_EXTRA_PROBE=absent", "PATH=seen", "HOME=seen"] {
        assert!(plain.contains(line), "{line}: {plain}");
    }
    for line in ["KAGENT_TOKEN=absent", "ANTHROPIC_API_KEY=absent", "SSH_AUTH_SOCK=seen", "H3_EXTRA_PROBE=seen"] {
        assert!(ssh.contains(line), "{line}: {ssh}");
    }
    let names: Vec<&str> = plain.lines().last().unwrap_or("").split_whitespace().collect();
    let allowed = kagent_core::workflow::checks::ALLOWED_ENV;
    assert!(names.iter().all(|n| allowed.contains(n) || *n == "PWD" || *n == "SHLVL" || *n == "_"), "only allowed names (and what sh sets itself): {names:?}");
}

#[tokio::test]
async fn stop_and_stop_all_kill_a_running_check() {
    let w = chk("  - name: hangs\n    argv: [sh, hang.sh]\n    timeout: 300\n", 3, false).await;
    script(&w.project, "hang.sh", &with_child(&w.project, "sleep 300"));
    w.model.script(IMPL, vec![say(REPORT), say(REPORT)]);
    let id = w.start("chk", "build it").await.id;
    approve(&w, &id);
    let pid = read_pid(&w.project.join("child.pid")).await;
    w.engine.stop_run(&id).await.unwrap();
    gone(pid).await;
    assert_eq!(w.until_task(&id, "T1", TaskState::Stopped).await.rounds.len(), 0, "a cut check is no result");
    // Stop all (the kill switch) reaches a check too: the task fails, it does not go back to the implementer.
    std::fs::remove_file(w.project.join("child.pid")).unwrap();
    let id = w.start("chk", "build it").await.id;
    let pid = read_pid(&w.project.join("child.pid")).await;
    w.agent.stop_all().await;
    gone(pid).await;
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    assert!(t.error.contains("the check \"hangs\" was stopped (Stop all)"), "{}", t.error);
}

/// Stop all belongs to the agent it is pressed on: another agent in the same process (a second daemon's agent in a test binary)
/// pressing it does not cut this agent's check.
#[tokio::test]
async fn stop_all_of_another_agent_leaves_a_running_check_alone() {
    let hangs = "  - name: hangs\n    argv: [sh, hang.sh]\n    timeout: 300\n";
    let (mine, other) = (chk(hangs, 3, false).await, chk(hangs, 3, false).await);
    let mut ids = Vec::new();
    for w in [&mine, &other] {
        script(&w.project, "hang.sh", &with_child(&w.project, "sleep 300"));
        w.model.script(IMPL, vec![say(REPORT)]);
        let id = w.start("chk", "build it").await.id;
        approve(w, &id);
        ids.push(id);
    }
    let (my_pid, other_pid) = (read_pid(&mine.project.join("child.pid")).await, read_pid(&other.project.join("child.pid")).await);
    other.agent.stop_all().await;
    gone(other_pid).await;
    other.until_task(&ids[1], "T1", TaskState::Failed).await;
    assert!(alive(my_pid), "the other agent's Stop all killed this agent's check");
    assert_eq!((mine.run(&ids[0]).state, mine.task(&ids[0], "T1").error.as_str()), (RunState::Working, ""), "this agent's check still runs");
    mine.engine.stop_run(&ids[0]).await.unwrap();
    gone(my_pid).await;
}
