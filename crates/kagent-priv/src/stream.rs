//! A child whose output is read line by line while it runs (update and upgrade,
//! priv-ops.md section 6.5): its own process group, stdin closed, the fixed environment,
//! a time limit that kills the whole group, and the owner's stop request.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::system::{cap_tail, Flow, RunOutput, Watch, CHILD_ENV};

/// Send `TERM` or `KILL` to every process of the group.
fn kill_group(pgid: u32, signal: &str) {
    let _ = Command::new("/bin/kill").args(["-s", signal, "--", &format!("-{pgid}")]).env_clear().envs(CHILD_ENV.iter().copied()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Split a stream into lines (`\n` or `\r`), each to `tx`, and keep the bytes.
fn pump(mut from: impl Read + Send + 'static, tx: mpsc::Sender<String>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let mut line = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = match from.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            for &b in &buf[..n] {
                if b == b'\n' || b == b'\r' {
                    if !line.is_empty() {
                        let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                        line.clear();
                    }
                } else if line.len() < 4096 {
                    line.push(b);
                }
            }
            all.extend_from_slice(&buf[..n]);
            // Keep the tail only: the response is capped anyway.
            if all.len() > 4 * crate::system::OUTPUT_CAP {
                all.drain(..all.len() - crate::system::OUTPUT_CAP);
            }
        }
        if !line.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
        }
        all
    })
}

pub fn run_lines(argv: &[String], timeout: Duration, w: &mut dyn Watch, stop_flag: &Path) -> RunOutput {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]).env_clear().envs(CHILD_ENV.iter().copied()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return RunOutput { exit: None, stderr: format!("spawn {}: {e}", argv[0]), ..Default::default() },
    };
    let pgid = child.id();
    let (tx, rx) = mpsc::channel();
    let t_out = pump(child.stdout.take().expect("piped"), tx.clone());
    let t_err = pump(child.stderr.take().expect("piped"), tx);
    let deadline = Instant::now() + timeout;
    let (mut timed_out, mut stopped) = (false, false);
    let emit = |w: &mut dyn Watch| {
        use std::io::Write;
        let lines = w.drain();
        if lines.is_empty() {
            return;
        }
        let mut out = std::io::stdout().lock();
        for l in lines {
            let _ = writeln!(out, "{l}");
        }
        let _ = out.flush();
    };
    loop {
        // The deadline and the stop flag are checked on every turn, also while lines keep coming (security review F5).
        let closed = match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(line) => {
                if w.line(&line) == Flow::Stop && !stopped {
                    stopped = true;
                    kill_group(pgid, "TERM");
                }
                emit(w);
                false
            }
            // Both streams closed: the child is done (or detached its output).
            Err(mpsc::RecvTimeoutError::Disconnected) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
        };
        if closed {
            break;
        }
        if Instant::now() >= deadline && !timed_out {
            timed_out = true;
            kill_group(pgid, "KILL");
        }
        if stop_flag.exists() {
            let _ = std::fs::remove_file(stop_flag);
            if w.stop_requested() == Flow::Stop && !stopped {
                stopped = true;
                kill_group(pgid, "TERM");
            }
            emit(w);
        }
    }
    let status = child.wait().ok();
    RunOutput {
        exit: if stopped { None } else { status.and_then(|s| s.code()) },
        stdout: cap_tail(t_out.join().unwrap_or_default()),
        stderr: cap_tail(t_err.join().unwrap_or_default()),
        timed_out,
    }
}
