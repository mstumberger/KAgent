//! The one place that builds a `systemd-run` command line (training.md, the rule under Mechanisms). Since systemd 254 `systemd-run` can
//! expand `${VAR}`, a `$VAR` that stands alone and `$$` in the arguments of the command it runs (for `--scope` itself, from its own
//! environment); with `--scope` that is on by default from 258 (NEWS, "CHANGES WITH 254" and "CHANGES WITH 258"). A command with a `$`
//! would then run as something else than what was asked or approved. The command is passed through unchanged: a `systemd-run` of 254 or
//! later gets `--expand-environment=no` before `--`; an older one does not expand with `--scope` and gets the line as it is. One whose
//! version cannot be read gets the flag too: an old one refuses the unknown option and the run fails where it can be seen, never altered.

use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// The first systemd with `--expand-environment` (man systemd-run: "Added in version 254").
const FIRST_WITH_FLAG: u32 = 254;
pub const NO_EXPAND: &str = "--expand-environment=no";
/// How long one question to `systemd-run` may take: a hung one must not hold every caller.
const PROBE_LIMIT: Duration = Duration::from_secs(2);

/// How the command after `--` is kept from systemd's expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expand {
    /// `--expand-environment=no` before `--`.
    Flag,
    /// Nothing added: a `systemd-run` older than 254, which does not expand with `--scope`.
    Verbatim,
}

/// `head` (the program and its options, without `--`), then `--` and `argv` unchanged, with the flag when `how` says so.
pub fn line(head: Vec<String>, argv: Vec<String>, how: Expand) -> Vec<String> {
    let mut a = head;
    if how == Expand::Flag {
        a.push(NO_EXPAND.into());
    }
    a.push("--".into());
    a.extend(argv);
    a
}

/// What the `systemd-run` on `PATH` needs.
pub fn installed() -> Expand {
    installed_at("systemd-run")
}

/// What the `systemd-run` at `program` (the one that will run) needs; asked once per path and process.
pub fn installed_at(program: &str) -> Expand {
    installed_at_within(program, PROBE_LIMIT)
}

/// `installed_at` where each question to the program may take at most `limit` (the per-path cache is the same).
fn installed_at_within(program: &str, limit: Duration) -> Expand {
    static CACHE: OnceLock<Mutex<HashMap<String, Expand>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(how) = cache.lock().unwrap().get(program) {
        return *how;
    }
    let how = probe_within(program, limit);
    *cache.lock().unwrap().entry(program.to_string()).or_insert(how)
}

/// Ask `program`: its version first, else whether its help names the option.
pub fn probe(program: &str) -> Expand {
    probe_within(program, PROBE_LIMIT)
}

/// `probe` where each question may take at most `limit`; one that takes longer is ended and the answer is the flag.
pub fn probe_within(program: &str, limit: Duration) -> Expand {
    match ask(program, "--version", limit) {
        Asked::TimedOut => Expand::Flag,
        Asked::Text(v) => decide(Some(&v), || ask(program, "--help", limit).text()),
        Asked::Nothing => decide(None, || ask(program, "--help", limit).text()),
    }
}

enum Asked {
    Text(String),
    Nothing,
    TimedOut,
}

impl Asked {
    fn text(self) -> Option<String> {
        match self {
            Self::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// `program arg`'s output when it ends well within `limit`; a run past it is killed with its group.
fn ask(program: &str, arg: &str, limit: Duration) -> Asked {
    crate::footprint::note_spawn(program);
    let child = Command::new(program).arg(arg).env_clear().envs(super::outer_env()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0).spawn();
    let Ok(child) = child else { return Asked::Nothing };
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(limit) {
        Ok(Ok(out)) if out.status.success() => Asked::Text(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(_) => Asked::Nothing,
        Err(_) => {
            crate::tools::exec::kill_group(pid, "KILL");
            Asked::TimedOut
        }
    }
}

/// The choice from the text of `--version` (first line `systemd 259 (...)`), else from `--help` (pure, tested). No answer: the flag.
pub fn decide(version: Option<&str>, help: impl FnOnce() -> Option<String>) -> Expand {
    if let Some(n) = version.and_then(version_number) {
        return if n >= FIRST_WITH_FLAG { Expand::Flag } else { Expand::Verbatim };
    }
    match help() {
        Some(h) if !h.contains("--expand-environment") => Expand::Verbatim,
        _ => Expand::Flag,
    }
}

/// The number on the first line of `systemd-run --version`: the first word that starts with a digit, its leading digits.
fn version_number(text: &str) -> Option<u32> {
    let first = text.lines().next()?;
    let word = first.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    word.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn unshare_script() -> (Vec<String>, String) {
        let job = super::super::Job { argv: v(&["cargo", "test"]), work: "/w".into(), target: None, toolchain: None, env: Vec::new(), timeout: Duration::from_secs(5), memory_mb: 64, tasks_max: 16 };
        let inner = super::super::command_line(super::super::Mechanism::Unshare, &job, "/home/me");
        let script = inner.iter().find(|x| x.contains("shift 4")).expect("the fixed script").clone();
        (inner, script)
    }

    #[test]
    fn the_flag_goes_before_the_command_and_the_command_is_untouched() {
        let a = line(v(&["systemd-run", "--user", "--scope"]), v(&["printf", "%s", "${PATH}-$$-$HOME-$f-$1"]), Expand::Flag);
        assert_eq!(a, v(&["systemd-run", "--user", "--scope", NO_EXPAND, "--", "printf", "%s", "${PATH}-$$-$HOME-$f-$1"]));
    }

    #[test]
    fn an_old_systemd_run_gets_the_command_as_it_is_and_no_flag() {
        let argv = v(&["bash", "-c", "f=ok; echo \"$f\" $$", "${PATH}", "exec \"$0\" \"$@\""]);
        let a = line(v(&["systemd-run", "--scope"]), argv.clone(), Expand::Verbatim);
        assert_eq!(a[..3], v(&["systemd-run", "--scope", "--"])[..]);
        assert_eq!(a[3..], argv[..], "no $ doubled: before 254 --scope does not expand, so a $$ would reach the program");
    }

    #[test]
    fn the_version_decides_and_without_an_answer_the_flag_is_used() {
        let never = || -> Option<String> { panic!("the help is not asked when the version answers") };
        assert_eq!(decide(Some("systemd 259 (259.9-0ubuntu0.1)\n+PAM +AUDIT"), never), Expand::Flag);
        assert_eq!(decide(Some("systemd 254 (254.5-1)\n"), never), Expand::Flag);
        assert_eq!(decide(Some("systemd 253 (253.7)\n"), never), Expand::Verbatim);
        assert_eq!(decide(Some("systemd 245 (245.4-4ubuntu3.22)\n"), never), Expand::Verbatim);
        assert_eq!(decide(Some("no number here"), || Some("  --expand-environment=BOOL  Control expansion".into())), Expand::Flag);
        assert_eq!(decide(None, || Some("  --scope  Run this as scope".into())), Expand::Verbatim, "a help without the option: an old one");
        assert_eq!(decide(None, || None), Expand::Flag, "no answer: the flag, so an old one fails visibly instead of running something else");
    }

    #[test]
    fn the_sandbox_scope_puts_the_flag_before_the_command_or_leaves_it_alone() {
        let argv = v(&["bash", "-c", "f=ok; echo \"$f\"", "sh", "$1"]);
        let a = super::super::scoped_with(argv.clone(), "u", "KAgent training check", 256, 64, Expand::Flag);
        let dash = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(a[..5], v(&["systemd-run", "--user", "--scope", "--collect", "--quiet"])[..]);
        assert!(a[..dash].contains(&"--property=MemoryMax=256M".to_string()) && a[..dash].contains(&"--property=TasksMax=64".to_string()));
        assert_eq!((a[dash - 1].as_str(), &a[dash + 1..]), (NO_EXPAND, &argv[..]));
        let a = super::super::scoped_with(argv.clone(), "u", "KAgent training check", 256, 64, Expand::Verbatim);
        let dash = a.iter().position(|x| x == "--").unwrap();
        assert!(!a.iter().any(|x| x == NO_EXPAND));
        assert_eq!(a[dash + 1..], argv[..]);
        assert_eq!(super::super::scoped_as(v(&["true"]), "u", "d", 1, 1), super::super::scoped_with(v(&["true"]), "u", "d", 1, 1, installed()), "the scope asks the installed systemd-run");
    }

    /// The Unshare mechanism's fixed script (`$1` to `$4`, `"$@"`) is part of the command: it reaches the scope as it was written.
    #[test]
    fn the_unshare_script_reaches_the_scope_intact() {
        let (inner, script) = unshare_script();
        assert!(script.contains("\"$1\"") && script.contains("\"$4\"") && script.contains("\"$@\""), "{script}");
        for how in [Expand::Flag, Expand::Verbatim] {
            let a = super::super::scoped_with(inner.clone(), "u", "d", 256, 64, how);
            assert_eq!(a[a.iter().position(|x| x == "--").unwrap() + 1..], inner[..], "{how:?}: the script and its arguments unchanged");
        }
    }

    /// Gated on a working user systemd: the real `systemd-run --user --scope` prints exactly what it was given. Prints one NOT RUN line
    /// where there is none.
    #[tokio::test]
    async fn the_real_systemd_run_prints_the_text_as_it_was_given() {
        let probe_unit = format!("kagent-sysrun-probe-{}", super::super::short_id());
        let works = super::super::have("systemd-run") && super::super::run_argv(&super::super::scoped_as(v(&["true"]), &probe_unit, "KAgent probe", 64, 16), Duration::from_secs(10), None).await.code == Some(0);
        if !works {
            eprintln!("NOT RUN: no user systemd (systemd-run --user --scope did not start `true`)");
            return;
        }
        let (_, script) = unshare_script();
        for text in ["${PATH}-$$-$HOME-$f-$1", "$HOME", "$f", "$@", script.as_str()] {
            let unit = format!("kagent-sysrun-{}", super::super::short_id());
            let a = super::super::scoped_as(v(&["printf", "%s", text]), &unit, "KAgent test", 64, 16);
            let out = super::super::run_argv(&a, Duration::from_secs(10), Some(&unit)).await;
            assert_eq!((out.code, out.stdout.as_str()), (Some(0), text), "{:?}: {}", installed(), out.stderr);
        }
    }

    fn fake(dir: &std::path::Path, name: &str, body: &str) -> String {
        let p = dir.join(name);
        crate::testkit::write_program(&p, format!("#!/bin/sh\n{body}\n"));
        p.display().to_string()
    }

    #[test]
    fn the_probe_asks_the_binary_that_will_run_and_cannot_hang() {
        let d = tempfile::tempdir().unwrap();
        let old = fake(d.path(), "old-systemd-run", "echo 'systemd 249 (249.11-0ubuntu3)'");
        let new = fake(d.path(), "new-systemd-run", "echo 'systemd 258 (258.1)'");
        let patient = Duration::from_secs(60); // the answers are asked per path and cached; how long the machine takes is not the question
        assert_eq!(installed_at_within(&old, patient), Expand::Verbatim, "per path: the old one");
        assert_eq!(installed_at_within(&new, patient), Expand::Flag, "per path: the new one");
        assert_eq!(installed_at_within(&old, Duration::from_millis(1)), Expand::Verbatim, "cached: not asked again");
        let hung = fake(d.path(), "hung-systemd-run", "exec sleep 30");
        let started = std::time::Instant::now();
        assert_eq!(probe_within(&hung, Duration::from_millis(300)), Expand::Flag, "a hung probe: the flag");
        assert!(started.elapsed() < Duration::from_secs(5), "the probe ended at its limit: {:?}", started.elapsed());
        assert_eq!(probe("/nonexistent/systemd-run"), Expand::Flag, "no answer at all: the flag");
    }

    #[test]
    fn a_slow_answer_within_the_limit_is_still_read() {
        let d = tempfile::tempdir().unwrap();
        let slow = fake(d.path(), "slow-systemd-run", "sleep 1; echo 'systemd 249 (249.11-0ubuntu3)'");
        assert_eq!(probe_within(&slow, Duration::from_secs(60)), Expand::Verbatim);
    }
}
