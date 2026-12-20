//! A program that does not exit (tools.md section 5, #309): a window or a server run in the foreground is killed at the time
//! limit, and a weak model then runs it again and again as `timeout N <program>`. The shell's answer names the way to start a
//! program and leave it running: `shell` with `background: true`, or `open` for an installed app. A hint only; nothing is refused.

use super::exec::ExecResult;

/// The line added to the answer of a command the time limit killed.
pub const NOT_EXITED: &str = "This program did not exit and was killed at the time limit. To start a program and leave it running (a window, a server), call shell again with background: true (read its output with task_output, stop it with task_stop), or use open for an installed app.";

/// Exit code of `timeout` when it killed the program.
const TIMEOUT_CODE: i32 = 124;

/// The line runs a program through `timeout`, on the parsed command (`timeout 5 x`, `/usr/bin/timeout -k 1 3 x`, after a pipe or in
/// `bash -c`); a word `timeout` in an argument or in quoted text is not one (security review 1 of #309).
fn runs_timeout(command: &str) -> bool {
    crate::safety::programs(command).iter().any(|p| p.prefixes.iter().any(|x| x == "timeout"))
}

/// Did the program not exit by itself: the time limit of the call killed it, or `timeout` in the line did (the line's exit code is
/// 124; what the output says is not read: a program's text decides nothing).
pub fn not_exited(command: &str, r: &ExecResult) -> bool {
    r.timed_out || (runs_timeout(command) && r.code == Some(TIMEOUT_CODE))
}

/// `out` with the hint line when the program did not exit.
pub fn with_hint(command: &str, r: &ExecResult, mut out: String) -> String {
    if not_exited(command, r) {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(NOT_EXITED);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(code: Option<i32>, stdout: &str, timed_out: bool) -> ExecResult {
        ExecResult { code, stdout: stdout.into(), stderr: String::new(), timed_out }
    }

    /// The owner's session of 2026-12-19: a window program run as `timeout N <program>` nine times. The hint comes when the line's exit
    /// code is 124 or the call's own limit killed it.
    #[test]
    fn a_program_killed_by_timeout_or_the_time_limit_gets_the_hint() {
        let prog = "/home/o/build/run/App";
        for (cmd, r) in [
            (format!("timeout 2 {prog}"), result(Some(124), "", false)),
            (format!("cd /b && timeout 2 {prog} 2>&1 | tee log; exit ${{PIPESTATUS[0]}}"), result(Some(124), "", false)),
            (format!("/usr/bin/timeout -k 1 2 {prog}"), result(Some(124), "", false)),
            (prog.to_string(), result(None, "", true)),
        ] {
            assert!(not_exited(&cmd, &r), "{cmd}");
            let out = with_hint(&cmd, &r, r.render());
            assert!(out.ends_with(NOT_EXITED) && out.contains("background: true") && out.contains("open"), "{out}");
        }
    }

    /// The shell tool itself: a program `timeout` killed answers with the hint, one that exits does not.
    #[tokio::test]
    async fn the_shell_answers_a_killed_program_with_the_hint() {
        use crate::tool::{Tool, ToolContext};
        let t = crate::tools::shell::Shell::new();
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(10), 16_000);
        let out = t.call(serde_json::json!({"command": "timeout 1 sleep 5"}), ctx.clone()).await.unwrap();
        assert!(out.content.ends_with(NOT_EXITED), "{}", out.content);
        let out = t.call(serde_json::json!({"command": "timeout 5 echo test"}), ctx).await.unwrap();
        assert!(!out.content.contains(NOT_EXITED), "{}", out.content);
    }

    #[test]
    fn a_program_that_exits_gets_no_hint() {
        for (cmd, r) in [
            ("timeout 1 echo test", result(Some(0), "test\n", false)),
            ("ls -la", result(Some(0), "a\n", false)),
            ("grep -c x f", result(Some(0), "124\n", false)),
            ("make", result(Some(124), "", false)),
            ("timeout 5 make", result(Some(2), "error 1241\n", false)),
            // Security review 1 of #309: the output decides nothing, and a word `timeout` that is not the prefix is not one.
            ("timeout 5 ./App 2>&1 || echo \"exit code: $?\"", result(Some(0), "exit code: 124\n", false)),
            ("./App --timeout 5", result(Some(124), "", false)),
            ("echo 'timeout' && ./App", result(Some(124), "", false)),
        ] {
            assert!(!not_exited(cmd, &r), "{cmd}");
            assert_eq!(with_hint(cmd, &r, "x".into()), "x");
        }
    }
}
