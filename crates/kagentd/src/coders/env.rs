//! What a coder process gets (coders.md section 1): a short allow list of the daemon's environment, never KAgent's token or a
//! provider's key, and the command in a login shell and its own systemd scope when asked and possible.

use std::path::Path;

/// The names that pass: where the tool lives and finds its own login (its files in the home folder, the keyring through the
/// session bus), the locale, the proxy and the certificates of the machine. Nothing else of the daemon's environment.
pub const ALLOW: [&str; 27] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LANGUAGE", "LC_ALL", "LC_CTYPE", "TMPDIR", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "DBUS_SESSION_BUS_ADDRESS",
    "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_FILE", "SSL_CERT_DIR", "NODE_EXTRA_CA_CERTS", "TZ", "COLORTERM",
];

/// A name that never passes, even if it is added to the list: KAgent's own variables, and anything that looks like a secret.
pub fn never(name: &str) -> bool {
    let upper = name.to_uppercase();
    upper.starts_with("KAGENT") || ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"].iter().any(|w| upper.contains(w))
}

/// The environment of a run from `vars` (the daemon's), with `extra` of the adapter, and a plain terminal.
pub fn build(vars: impl IntoIterator<Item = (String, String)>, extra: &[(String, String)]) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = vars.into_iter().filter(|(k, _)| ALLOW.contains(&k.as_str()) && !never(k)).collect();
    env.push(("TERM".into(), "dumb".into()));
    env.push(("NO_COLOR".into(), "1".into()));
    for (k, v) in extra {
        if !env.iter().any(|(have, _)| have == k) {
            env.push((k.clone(), v.clone()));
        }
    }
    env
}

/// The command as the process list shows it: with `login_shell`, `$SHELL -l -c 'exec "$0" "$@"' <binary> <args...>` (the
/// environment of the owner's terminal); then in a scope of its own when KAgent runs under systemd.
pub fn command(binary: &str, args: &[String], login_shell: bool, shell: &str, scope: Option<(&Path, &str)>) -> Vec<String> {
    command_wrapped(binary, args, login_shell, shell, scope, |a| a)
}

/// As `command`, with `wrap` around the command inside the scope (the files-only box, workflows.md section 29.7).
pub fn command_wrapped(binary: &str, args: &[String], login_shell: bool, shell: &str, scope: Option<(&Path, &str)>, wrap: impl FnOnce(Vec<String>) -> Vec<String>) -> Vec<String> {
    let mut argv = vec![binary.to_string()];
    argv.extend(args.iter().cloned());
    if login_shell {
        let mut wrapped = vec![shell.to_string(), "-l".into(), "-c".into(), "exec \"$0\" \"$@\"".into()];
        wrapped.extend(argv);
        argv = wrapped;
    }
    let argv = wrap(argv);
    match scope {
        Some((systemd_run, description)) => crate::appwin::scope::in_scope_named(argv, true, Some(systemd_run), description),
        None => argv,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn only_the_short_list_passes_and_no_secret_is_in_it() {
        let env = build(
            vars(&[("PATH", "/bin"), ("HOME", "/h"), ("KAGENT_TOKEN", "tok"), ("KAGENT_HOME", "/x"), ("ANTHROPIC_API_KEY", "k1"), ("GEMINI_API_KEY", "k2"), ("OPENROUTER_API_KEY", "k3"), ("AWS_SECRET_ACCESS_KEY", "k4"), ("EDITOR", "vi"), ("CLAUDECODE", "1"), ("CLAUDE_CODE_ENTRYPOINT", "cli"), ("LANG", "C")]),
            &[("OPENCODE_PERMISSION".into(), "{}".into())],
        );
        let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, ["PATH", "HOME", "LANG", "TERM", "NO_COLOR", "OPENCODE_PERMISSION"]);
        for (k, v) in &env {
            assert!(!["tok", "k1", "k2", "k3", "k4"].contains(&v.as_str()), "{k}");
        }
        assert!(ALLOW.iter().all(|n| !never(n)), "the allow list holds no secret-looking name");
    }

    #[test]
    fn the_command_may_go_through_a_login_shell_and_a_scope() {
        let args = vec!["-p".to_string()];
        assert_eq!(command("/b/claude", &args, false, "/bin/zsh", None), ["/b/claude", "-p"]);
        assert_eq!(command("/b/claude", &args, true, "/bin/zsh", None), ["/bin/zsh", "-l", "-c", "exec \"$0\" \"$@\"", "/b/claude", "-p"]);
        let scoped = command("/b/claude", &args, false, "/bin/zsh", Some((Path::new("/usr/bin/systemd-run"), "KAgent coder abc")));
        assert_eq!(scoped[..4], ["/usr/bin/systemd-run", "--user", "--scope", "--collect"]);
        assert_eq!(scoped[scoped.len() - 2..], ["/b/claude", "-p"]);
    }
}
