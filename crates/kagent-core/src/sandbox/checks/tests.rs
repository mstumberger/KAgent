//! The command line of a sandboxed check holds the promises of workflows.md section 23.3 (pure: nothing is started), the stripped git
//! config, the git layout of a worktree, the environment inside, and the probe on this machine.

use super::*;

fn job(dir: &Path, network: bool) -> CheckJob {
    let home = dir.join("home/me");
    std::fs::create_dir_all(home.join(".cargo")).unwrap();
    std::fs::write(home.join(".cargo/credentials.toml"), "t").unwrap();
    let root = dir.join("proj");
    std::fs::create_dir_all(&root).unwrap();
    CheckJob { argv: vec!["cargo".into(), "test".into()], cwd: root.clone(), root, grants: vec![home.join(".cargo")], network, env: vec![("PATH".into(), "/usr/bin".into()), ("SSH_AUTH_SOCK".into(), "/run/user/1/ssh".into()), ("TMPDIR".into(), "/var/x".into())], forbidden: Forbidden::new(&home, &[]), timeout: Duration::from_secs(60), memory_mb: 512, tasks_max: 64, scratch: dir.join("scratch") }
}

#[test]
fn the_command_line_holds_the_promises() {
    let d = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(d.path()).unwrap();
    let j = job(&dir, false);
    let a = bwrap_line(Path::new("/usr/bin/bwrap"), &j).unwrap();
    for must in ["--unshare-net", "--unshare-pid", "--unshare-user", "--disable-userns", "--die-with-parent", "--clearenv", "--new-session"] {
        assert!(a.iter().any(|x| x == must), "{must} in {a:?}");
    }
    let at = |flag: &str, from: &str, to: &str| a.windows(3).any(|w| w[0] == flag && w[1] == from && w[2] == to);
    let (root, cargo) = (s(&j.root), s(&dir.join("home/me/.cargo")));
    assert!(at("--bind", &root, &root), "the task's folder read-write at its own path");
    assert!(at("--ro-bind", &cargo, &cargo), "the grant read-only at its own path");
    assert!(at("--ro-bind", "/dev/null", &format!("{cargo}/credentials.toml")), "the credential file is masked");
    assert!(!a.iter().any(|x| x == "/run" || x == "/home" || x.starts_with("/run/")), "no /run, no /home: {a:?}");
    assert!(!a.windows(2).any(|w| (w[0] == "--bind" || w[0] == "--ro-bind") && w[1] == s(&dir.join("home/me"))), "the home folder itself is never bound");
    assert!(a.windows(2).any(|w| w[0] == "--remount-ro" && w[1] == "/"));
    assert!(a.windows(2).any(|w| w[0] == "--chdir" && w[1] == root));
    let env: Vec<&str> = a.windows(2).filter(|w| w[0] == "--setenv").map(|w| w[1].as_str()).collect();
    assert!(!env.contains(&"SSH_AUTH_SOCK"), "{env:?}");
    assert!(a.windows(3).any(|w| w[0] == "--setenv" && w[1] == "TMPDIR" && w[2] == "/tmp"));
    // The binds that matter come before `--remount-ro /`, the command after `--`.
    let dash = a.iter().position(|x| x == "--").unwrap();
    assert_eq!(&a[a.len() - 2..], ["cargo", "test"]);
    assert!(a.iter().position(|x| x == "--remount-ro").unwrap() < dash);
    let with_net = bwrap_line(Path::new("/usr/bin/bwrap"), &job(&dir, true)).unwrap();
    assert!(!with_net.iter().any(|x| x == "--unshare-net"), "the tick keeps the network");
}

#[test]
fn the_git_config_inside_holds_no_url_header_or_include() {
    let text = "[core]\n\trepositoryformatversion = 1\n\tfilemode = true\n\tbare = false\n\thooksPath = /evil\n[remote \"origin\"]\n\turl = https://user:SECRET@example.com/x.git\n[http]\n\textraHeader = Authorization: Bearer SECRET\n[include]\n\tpath = /home/me/.secret\n[extensions]\n\tobjectFormat = sha256\n\tworktreeConfig = true\n[filter \"lfs\"]\n\tclean = evil\n";
    let out = stripped_config(text);
    assert_eq!(out, "[core]\n\trepositoryformatversion = 1\n\tbare = false\n[extensions]\n\tobjectformat = sha256\n\tworktreeconfig = true\n");
    assert!(!out.contains("SECRET") && !out.contains("evil"));
}

#[test]
fn a_worktree_finds_its_common_git_folder() {
    let d = tempfile::tempdir().unwrap();
    let p = std::fs::canonicalize(d.path()).unwrap();
    std::fs::create_dir_all(p.join("proj/.git/worktrees/w1")).unwrap();
    std::fs::create_dir_all(p.join("proj/.kagent/worktrees/w1")).unwrap();
    std::fs::write(p.join("proj/.git/worktrees/w1/commondir"), "../..\n").unwrap();
    std::fs::write(p.join("proj/.kagent/worktrees/w1/.git"), format!("gitdir: {}\n", p.join("proj/.git/worktrees/w1").display())).unwrap();
    let g = git_layout(&p.join("proj/.kagent/worktrees/w1")).unwrap();
    assert_eq!(g.common, p.join("proj/.git"));
    assert_eq!(git_layout(&p.join("proj")).unwrap().common, p.join("proj/.git"));
    assert!(git_layout(&p).is_none());
}

#[test]
fn the_environment_inside_has_no_session_variables() {
    let env = inner_env(&[("PATH".into(), "/usr/bin".into()), ("DBUS_SESSION_BUS_ADDRESS".into(), "unix:x".into()), ("DISPLAY".into(), ":0".into()), ("HOME".into(), "/elsewhere".into())], Path::new("/home/me"));
    let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, ["PATH", "HOME", "TMPDIR", "XDG_CACHE_HOME"]);
    assert_eq!(env[1].1, "/home/me");
}

#[tokio::test]
async fn without_bwrap_or_with_a_broken_one_the_state_is_not_available() {
    let d = tempfile::tempdir().unwrap();
    let st = probe(Some(d.path().as_os_str().to_owned())).await;
    assert!(!st.available && st.reason.contains("not installed"), "{st:?}");
    let fake = d.path().join("bwrap");
    std::fs::write(&fake, "#!/bin/sh\necho 'bwrap: setting up uid map: Permission denied' >&2\nexit 1\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let st = probe(Some(d.path().as_os_str().to_owned())).await;
    assert!(!st.available && st.reason.contains("Permission denied"), "{st:?}");
    assert!(outer_line(&st, &job(d.path(), false), "u").is_err(), "nothing can be built without a proven sandbox");
}

/// A check's or a worker's line inside the scope: the command after the scope's `--` is exactly the bwrap line, systemd's expansion off
/// (training.md, the rule under Mechanisms).
#[test]
fn inside_the_scope_the_check_reaches_bwrap_unexpanded() {
    let d = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(d.path()).unwrap();
    let mut j = job(&dir, false);
    j.argv = vec!["bash".into(), "-c".into(), "f=ok; echo \"$f\" ${HOME} $$".into()];
    let st = State { available: true, tool: "bubblewrap".into(), version: "0".into(), scope: true, reason: String::new(), program: "/usr/bin/bwrap".into() };
    let inner = bwrap_line(Path::new("/usr/bin/bwrap"), &j).unwrap();
    for description in [None, Some("KAgent worker command")] {
        let a = match description {
            None => outer_line(&st, &j, "u1").unwrap(),
            Some(d) => outer_line_as(&st, &j, "u1", d).unwrap(),
        };
        assert_eq!(a[0], "systemd-run");
        let dash = a.iter().position(|x| x == "--").unwrap();
        match super::super::sysrun::installed() {
            super::super::sysrun::Expand::Flag => {
                assert_eq!(a[dash - 1], "--expand-environment=no", "{a:?}");
                assert_eq!(a[dash + 1..], inner[..], "the line inside is unchanged");
            }
            super::super::sysrun::Expand::Escape => {
                let escaped: Vec<String> = inner.iter().map(|x| x.replace('$', "$$")).collect();
                assert_eq!(a[dash + 1..], escaped[..], "every $ doubled for an old systemd-run");
            }
        }
    }
    let st = State { scope: false, ..st };
    assert_eq!(outer_line(&st, &j, "u1").unwrap(), inner, "without the scope: the bwrap line as it is");
}
