//! The app window's browser in a systemd scope of its own. Under systemd every process
//! of `kagentd.service` is killed when the unit stops, the browser and its helpers
//! included: they crashed and dumped a core at every daemon stop, and the window a
//! next daemon adopts (`AppWindows::adopt_existing`) was gone. In a scope of its own the
//! window outlives a daemon restart; `systemd-run --scope` executes the browser itself,
//! so the child's pid stays the browser's and `close` still ends it.

use std::path::Path;

use kagent_core::sandbox::sysrun::{self, Expand};

/// `argv` started in its own transient user scope when the daemon runs under systemd
/// (`under_systemd`: `INVOCATION_ID` is set) and `systemd-run` is at hand; else as it
/// is (pure, tested). The scope's description is fixed: by default systemd takes the
/// command line, which holds the API token in the URL.
pub fn in_own_scope(argv: Vec<String>, under_systemd: bool, systemd_run: Option<&Path>) -> Vec<String> {
    in_scope_named(argv, under_systemd, systemd_run, "KAgent window")
}

/// The same, with the description of the scope: the reader's browser is not a window. `argv` reaches the scope unchanged: systemd's
/// expansion of `$` is turned off (`kagent_core::sandbox::sysrun`).
pub fn in_scope_named(argv: Vec<String>, under_systemd: bool, systemd_run: Option<&Path>, description: &str) -> Vec<String> {
    match systemd_run.filter(|_| under_systemd) {
        Some(run) => scope_line(argv, run, description, sysrun::installed_at(&run.display().to_string())),
        None => argv,
    }
}

/// The scope's command line around `argv`, kept from expansion as `how` says (pure, tested).
pub fn scope_line(argv: Vec<String>, run: &Path, description: &str, how: Expand) -> Vec<String> {
    let head = vec![run.display().to_string(), "--user".into(), "--scope".into(), "--collect".into(), "--quiet".into(), format!("--description={description}")];
    sysrun::line(head, argv, how)
}

/// Whether this process is a systemd unit's (systemd sets `INVOCATION_ID` for it).
pub fn under_systemd() -> bool {
    std::env::var_os("INVOCATION_ID").is_some_and(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_systemd_the_browser_gets_a_scope_of_its_own() {
        let argv = vec!["/usr/bin/brave".to_string(), "--app=http://127.0.0.1:7878/?app#token=secret".into()];
        let run = Path::new("/usr/bin/systemd-run");
        let a = in_own_scope(argv.clone(), true, Some(run));
        assert_eq!(a, scope_line(argv.clone(), run, "KAgent window", sysrun::installed_at("/usr/bin/systemd-run")), "the window goes through the one scope line");
        let a = scope_line(argv.clone(), run, "KAgent window", Expand::Flag);
        assert_eq!(a[..8], ["/usr/bin/systemd-run", "--user", "--scope", "--collect", "--quiet", "--description=KAgent window", "--expand-environment=no", "--"]);
        assert_eq!(a[8..], argv[..], "the browser's own argv follows unchanged");
        assert!(!a[..8].iter().any(|x| x.contains("token")), "the token is not in the scope's description");
        assert_eq!(in_own_scope(argv.clone(), false, Some(run)), argv, "not under systemd: as it is");
        assert_eq!(in_own_scope(argv.clone(), true, None), argv, "no systemd-run: as it is");
    }

    #[test]
    fn the_reader_names_its_own_scope() {
        let argv = vec!["/usr/bin/brave-browser".to_string(), "--headless=new".into()];
        let a = scope_line(argv.clone(), Path::new("/usr/bin/systemd-run"), "KAgent reader", Expand::Flag);
        assert_eq!(a[5], "--description=KAgent reader");
        assert_eq!(a[8..], argv[..]);
        assert_eq!(in_scope_named(argv.clone(), false, Some(Path::new("/usr/bin/systemd-run")), "KAgent reader"), argv);
    }

    #[test]
    fn a_dollar_in_the_command_reaches_the_scope_as_it_is() {
        let argv = vec!["printf".to_string(), "%s".into(), "${PATH}-$$-$HOME-$f-$1".into()];
        let run = Path::new("/usr/bin/systemd-run");
        let a = scope_line(argv.clone(), run, "KAgent coder", Expand::Flag);
        let dash = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(a[dash - 1], "--expand-environment=no", "the flag stands right before --");
        assert_eq!(a[dash + 1..], argv[..]);
        let a = scope_line(argv.clone(), run, "KAgent coder", Expand::Verbatim);
        assert!(!a.iter().any(|x| x.starts_with("--expand-environment")), "an old systemd-run does not know the flag");
        assert_eq!(a[a.len() - 3..], argv[..], "and gets the command as it is: before 254 --scope does not expand");
    }
}
