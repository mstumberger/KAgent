//! The one place that builds a `systemd-run` command line (training.md, the rule under Mechanisms). `systemd-run` expands `${VAR}`, a
//! `$VAR` that stands alone and `$$` in the arguments of the command it runs (for `--scope` itself, from its own environment), so a
//! command with a `$` would run as something else than what was asked or approved. The command is passed through unchanged: a
//! `systemd-run` that knows `--expand-environment` (254 and later) gets `--expand-environment=no` before `--`; an older one gets every `$`
//! of the arguments written as `$$`, which it turns back into one `$`.

use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// The first systemd with `--expand-environment` (man systemd-run: "Added in version 254").
const FIRST_WITH_FLAG: u32 = 254;
pub const NO_EXPAND: &str = "--expand-environment=no";

/// How the command after `--` is kept from systemd's expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expand {
    /// `--expand-environment=no` before `--`.
    Flag,
    /// Every `$` of the command as `$$`.
    Escape,
}

/// `head` (the program and its options, without `--`), then `--` and `argv`, kept from expansion as `how` says.
pub fn line(head: Vec<String>, argv: Vec<String>, how: Expand) -> Vec<String> {
    let mut a = head;
    match how {
        Expand::Flag => {
            a.push(NO_EXPAND.into());
            a.push("--".into());
            a.extend(argv);
        }
        Expand::Escape => {
            a.push("--".into());
            a.extend(argv.into_iter().map(|s| s.replace('$', "$$")));
        }
    }
    a
}

/// What the installed `systemd-run` (the one on `PATH`) needs; asked once per process.
pub fn installed() -> Expand {
    static ONCE: OnceLock<Expand> = OnceLock::new();
    *ONCE.get_or_init(|| probe("systemd-run"))
}

/// Ask `program`: its version first, else whether its help names the option. One that does not answer is escaped (right for every version).
pub fn probe(program: &str) -> Expand {
    let ask = |arg: &str| -> Option<String> {
        crate::footprint::note_spawn(program);
        let out = Command::new(program).arg(arg).env_clear().envs(super::outer_env()).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    decide(ask("--version").as_deref(), || ask("--help"))
}

/// The choice from the text of `--version` (first line `systemd 259 (...)`), else from `--help` (pure, tested).
pub fn decide(version: Option<&str>, help: impl FnOnce() -> Option<String>) -> Expand {
    if let Some(n) = version.and_then(version_number) {
        return if n >= FIRST_WITH_FLAG { Expand::Flag } else { Expand::Escape };
    }
    if help().is_some_and(|h| h.contains("--expand-environment")) {
        Expand::Flag
    } else {
        Expand::Escape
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

    #[test]
    fn the_flag_goes_before_the_command_and_the_command_is_untouched() {
        let a = line(v(&["systemd-run", "--user", "--scope"]), v(&["printf", "%s", "${PATH}-$$-$HOME-$f-$1"]), Expand::Flag);
        assert_eq!(a, v(&["systemd-run", "--user", "--scope", NO_EXPAND, "--", "printf", "%s", "${PATH}-$$-$HOME-$f-$1"]));
    }

    #[test]
    fn an_old_systemd_run_gets_every_dollar_doubled_and_nothing_else() {
        let a = line(v(&["systemd-run", "--description=a $x"]), v(&["bash", "-c", "f=ok; echo \"$f\" $$", "${PATH}"]), Expand::Escape);
        assert_eq!(a, v(&["systemd-run", "--description=a $x", "--", "bash", "-c", "f=ok; echo \"$$f\" $$$$", "$${PATH}"]));
        assert!(!a.contains(&NO_EXPAND.to_string()));
    }

    #[test]
    fn the_version_decides_and_the_help_is_asked_only_without_one() {
        let never = || -> Option<String> { panic!("the help is not asked when the version answers") };
        assert_eq!(decide(Some("systemd 259 (259.9-0ubuntu0.1)\n+PAM +AUDIT"), never), Expand::Flag);
        assert_eq!(decide(Some("systemd 254 (254.5-1)\n"), never), Expand::Flag);
        assert_eq!(decide(Some("systemd 253 (253.7)\n"), never), Expand::Escape);
        assert_eq!(decide(Some("systemd 245 (245.4-4ubuntu3.22)\n"), never), Expand::Escape);
        assert_eq!(decide(Some("no number here"), || Some("  --expand-environment=BOOL  Control expansion".into())), Expand::Flag);
        assert_eq!(decide(None, || Some("  --scope  Run this as scope".into())), Expand::Escape);
        assert_eq!(decide(None, || None), Expand::Escape, "no answer: escaped, right for every version");
    }

    #[test]
    fn the_sandbox_scope_puts_the_flag_before_the_command_or_doubles_every_dollar() {
        let argv = v(&["bash", "-c", "f=ok; echo \"$f\"", "sh", "$1"]);
        let a = super::super::scoped_with(argv.clone(), "u", "KAgent training check", 256, 64, Expand::Flag);
        let dash = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(a[..5], v(&["systemd-run", "--user", "--scope", "--collect", "--quiet"])[..]);
        assert!(a[..dash].contains(&"--property=MemoryMax=256M".to_string()) && a[..dash].contains(&"--property=TasksMax=64".to_string()));
        assert_eq!((a[dash - 1].as_str(), &a[dash + 1..]), (NO_EXPAND, &argv[..]));
        let a = super::super::scoped_with(argv, "u", "KAgent training check", 256, 64, Expand::Escape);
        let dash = a.iter().position(|x| x == "--").unwrap();
        assert!(!a.iter().any(|x| x == NO_EXPAND));
        assert_eq!(a[dash + 1..], v(&["bash", "-c", "f=ok; echo \"$$f\"", "sh", "$$1"])[..]);
        assert_eq!(super::super::scoped_as(v(&["true"]), "u", "d", 1, 1), super::super::scoped_with(v(&["true"]), "u", "d", 1, 1, installed()), "the scope asks the installed systemd-run");
    }

    /// The Unshare mechanism's fixed script (`$1` to `$4`, `"$@"`) is part of the command: it reaches the scope as it was written.
    #[test]
    fn the_unshare_script_reaches_the_scope_intact() {
        let job = super::super::Job { argv: v(&["cargo", "test"]), work: "/w".into(), target: None, toolchain: None, env: Vec::new(), timeout: std::time::Duration::from_secs(5), memory_mb: 256, tasks_max: 64 };
        let inner = super::super::command_line(super::super::Mechanism::Unshare, &job, "/home/me");
        let script = inner.iter().find(|x| x.contains("shift 4")).expect("the fixed script").clone();
        assert!(script.contains("\"$1\"") && script.contains("\"$4\"") && script.contains("\"$@\""), "{script}");
        let a = super::super::scoped_with(inner.clone(), "u", "d", 256, 64, Expand::Flag);
        assert_eq!(a[a.iter().position(|x| x == "--").unwrap() + 1..], inner[..], "with the flag: the script and its arguments unchanged");
        let a = super::super::scoped_with(inner, "u", "d", 256, 64, Expand::Escape);
        assert!(a.contains(&script.replace('$', "$$")), "for an old systemd-run: escaped, so it turns back into the same script");
    }

    /// Gated on a working user systemd: the real `systemd-run --user --scope` prints exactly what it was given, both ways. Prints one
    /// NOT RUN line where there is none.
    #[tokio::test]
    async fn the_real_systemd_run_prints_the_text_as_it_was_given() {
        let probe_unit = format!("kagent-sysrun-probe-{}", super::super::short_id());
        let works = super::super::have("systemd-run") && super::super::run_argv(&super::super::scoped_as(v(&["true"]), &probe_unit, "KAgent probe", 64, 16), std::time::Duration::from_secs(10), None).await.code == Some(0);
        if !works {
            eprintln!("NOT RUN: no user systemd (systemd-run --user --scope did not start `true`)");
            return;
        }
        let script = super::super::command_line(super::super::Mechanism::Unshare, &super::super::Job { argv: Vec::new(), work: "/w".into(), target: None, toolchain: None, env: Vec::new(), timeout: std::time::Duration::from_secs(5), memory_mb: 64, tasks_max: 16 }, "/home/me").into_iter().find(|x| x.contains("shift 4")).unwrap();
        let ways = match installed() {
            Expand::Flag => vec![Expand::Flag, Expand::Escape],
            Expand::Escape => vec![Expand::Escape],
        };
        for how in ways {
            for text in ["${PATH}-$$-$HOME-$f-$1", "$HOME", "$f", "$@", script.as_str()] {
                let unit = format!("kagent-sysrun-{}", super::super::short_id());
                let a = super::super::scoped_with(v(&["printf", "%s", text]), &unit, "KAgent test", 64, 16, how);
                let out = super::super::run_argv(&a, std::time::Duration::from_secs(10), Some(&unit)).await;
                assert_eq!((out.code, out.stdout.as_str()), (Some(0), text), "{how:?}: {}", out.stderr);
            }
        }
    }

    #[test]
    fn a_program_that_is_not_there_is_escaped() {
        assert_eq!(probe("/nonexistent/systemd-run"), Expand::Escape);
    }
}
