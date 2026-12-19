//! The sandbox of a speech engine with FAKE programs (shell scripts in the test's temporary folder), never whisper or Piper. These need
//! a proven bwrap: on a machine without it each test prints that it did not run, as the escape tests do (`KAGENT_IT_SANDBOX=1` makes
//! that a failure).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;

struct Rig {
    probe: Probe,
    _dir: tempfile::TempDir,
    prog: PathBuf,
    work: PathBuf,
}

async fn rig(name: &str, script: &str) -> Option<Rig> {
    let probe = crate::sandbox::probe_mechanisms().await;
    if probe.mechanism != Some(Mechanism::Bwrap) {
        if std::env::var("KAGENT_IT_SANDBOX").as_deref() == Ok("1") {
            panic!("KAGENT_IT_SANDBOX=1 and bwrap is not proven here: {:?}", probe.missing);
        }
        eprintln!("SANDBOX NOT AVAILABLE, speech test {name} NOT RUN: {:?}", probe.missing);
        return None;
    }
    let dir = tempfile::Builder::new().prefix("kagent-speech-sbx-").tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let bin = base.join("prog/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let prog = bin.join("fake-engine");
    std::fs::write(&prog, script).unwrap();
    std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
    let work = WorkDir::new(&base.join("run")).unwrap();
    let path = work.path.clone();
    std::mem::forget(work);
    Some(Rig { probe, _dir: dir, prog, work: path })
}

fn job(r: &Rig, args: &[&str]) -> SpeechJob {
    SpeechJob { program: r.prog.clone(), args: args.iter().map(|s| s.to_string()).collect(), read_only: vec![r.prog.parent().unwrap().parent().unwrap().to_path_buf()], work: r.work.clone(), timeout: Duration::from_secs(20), stdout_cap: 1024 * 1024, file_cap: 1024 * 1024, memory_mb: 512, tasks_max: 64, threads: 1, masks: Vec::new() }
}

/// The cgroup (as the host sees it) of the running program whose command line names `prog`, looked for during 3 s.
async fn cgroup_while_running(prog: &std::path::Path) -> Option<String> {
    let want = prog.display().to_string();
    for _ in 0..60 {
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let cmd = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
            let cmd = String::from_utf8_lossy(&cmd);
            if cmd.starts_with("/bin/sh\0") && cmd.contains(&want) {
                if let Ok(c) = std::fs::read_to_string(e.path().join("cgroup")) {
                    return Some(c);
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

fn text(out: &[u8]) -> String {
    String::from_utf8_lossy(out).into_owned()
}

#[tokio::test]
async fn the_fixed_arguments_arrive_as_given_and_the_environment_is_cleared() {
    let Some(r) = rig("args_env", "#!/bin/sh\nfor a in \"$@\"; do echo \"ARG:$a\"; done\nenv\nsleep 1\n").await else { return };
    let j = job(&r, &["-m", "a b; rm -rf ~", "$(id)", "$HOME", "${PATH}", "$$", "-f"]);
    let (ran, cgroup) = tokio::join!(run(&r.probe, &j), cgroup_while_running(&r.prog));
    let out = text(&ran.unwrap());
    let args: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("ARG:")).collect();
    assert_eq!(args, ["-m", "a b; rm -rf ~", "$(id)", "$HOME", "${PATH}", "$$", "-f"], "no shell: each argument as one, nothing expanded");
    // An argument with a `$` never takes the run out of its scope: where the probe found one, the program runs in it.
    if r.probe.scope {
        assert!(cgroup.as_deref().is_some_and(|c| c.contains("kagent-speech-")), "the run is in its scope: {cgroup:?}");
    }
    let vars: Vec<&str> = out.lines().filter(|l| !l.starts_with("ARG:")).filter_map(|l| l.split_once('=').map(|(k, _)| k)).collect();
    for k in &vars {
        assert!(["PATH", "LANG", "PYTHONNOUSERSITE", "HOME", "PWD", "SHLVL", "_", "OLDPWD"].contains(k), "{k} came from outside: {out}");
    }
    assert!(out.contains(&format!("HOME={}", r.work.display())) && out.contains("PATH=/usr/bin:/bin"), "{out}");
    assert!(!out.contains("CARGO") && !out.contains("DBUS_SESSION_BUS_ADDRESS") && !out.contains("XDG_RUNTIME_DIR"), "nothing of the daemon's environment");
}

#[tokio::test]
async fn a_program_that_hangs_is_killed_at_the_time_limit() {
    let Some(r) = rig("hang", "#!/bin/sh\nsleep 60\n").await else { return };
    let mut j = job(&r, &[]);
    j.timeout = Duration::from_secs(2);
    let started = Instant::now();
    assert_eq!(run(&r.probe, &j).await.unwrap_err(), SpeechFail::TimedOut(Duration::from_secs(2)));
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
}

#[tokio::test]
async fn a_program_that_prints_100_mb_is_cut() {
    let Some(r) = rig("flood", "#!/bin/sh\nhead -c 104857600 /dev/zero\necho DONE > \"$HOME/finished\"\n").await else { return };
    let started = Instant::now();
    let e = run(&r.probe, &job(&r, &[])).await.unwrap_err();
    assert_eq!(e, SpeechFail::TooMuchOutput(1024 * 1024));
    assert!(e.plain().contains("printed more than 1 MB"), "{}", e.plain());
    assert!(!r.work.join("finished").exists(), "the program was stopped, not left to finish");
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[tokio::test]
async fn there_is_no_network_no_home_and_only_the_work_folder_is_writable() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let home = std::env::var("HOME").unwrap_or_default();
    let script = "#!/bin/bash\nif (exec 3<>/dev/tcp/127.0.0.1/$1) 2>/dev/null; then echo NET_OPEN; else echo NET_CUT; fi\nif [ -n \"$(ls -A \"$2\" 2>/dev/null)\" ]; then echo HOME_VISIBLE; else echo HOME_HIDDEN; fi\ntouch \"$HOME/mine\" && echo WORK_WRITABLE\ntouch \"$3/planted\" 2>/dev/null && echo PROG_WRITABLE || echo PROG_READ_ONLY\n";
    let Some(r) = rig("confined", script).await else { return };
    let prog_dir = r.prog.parent().unwrap().display().to_string();
    let out = text(&run(&r.probe, &job(&r, &[&port.to_string(), &home, &prog_dir])).await.unwrap());
    assert!(out.contains("NET_CUT") && out.contains("HOME_HIDDEN") && out.contains("WORK_WRITABLE") && out.contains("PROG_READ_ONLY"), "{out}");
    assert!(r.work.join("mine").exists() && !Path::new(&prog_dir).join("planted").exists());
    drop(listener);
}

#[tokio::test]
async fn a_file_over_the_cap_cannot_be_written_and_a_failure_says_the_last_line() {
    let Some(r) = rig("fsize", "#!/bin/sh\necho 'starting' >&2\nhead -c 3000000 /dev/zero > \"$HOME/out.wav\" || { echo 'cannot write: too large' >&2; exit 3; }\n").await else { return };
    let e = run(&r.probe, &job(&r, &[])).await.unwrap_err();
    match &e {
        SpeechFail::Failed { said, code } => assert!(!said.is_empty() && said.contains("too large") && *code == Some(3), "the refusal is said: {said:?} {code:?}"),
        other => panic!("{other:?}"),
    }
    // What the program printed is marked as data wherever the error goes (security review 1, NIT 16).
    assert!(e.plain().contains(&format!("the program said {UNTRUSTED_SAID}: cannot write: too large")), "{}", e.plain());
    assert!(std::fs::metadata(r.work.join("out.wav")).map(|m| m.len()).unwrap_or(0) <= 1024 * 1024);
}

#[test]
fn a_work_folder_is_private_and_goes_away() {
    let dir = tempfile::tempdir().unwrap();
    let w = WorkDir::new(&dir.path().join("run")).unwrap();
    let f = w.put("in.wav", b"RIFF").unwrap();
    use std::os::unix::fs::MetadataExt;
    assert_eq!(std::fs::metadata(&w.path).unwrap().mode() & 0o777, 0o700);
    assert_eq!(std::fs::metadata(&f).unwrap().mode() & 0o777, 0o600);
    assert!(w.put("in.wav", b"x").is_err(), "a file is made new, never overwritten");
    assert!(w.put("../x", b"x").is_err() && w.put(".hidden", b"x").is_err());
    let p = w.path.clone();
    drop(w);
    assert!(!p.exists());
}

#[test]
fn the_command_line_has_no_shell_and_binds_only_what_it_names() {
    let j = SpeechJob { program: "/opt/w/bin/whisper-cli".into(), args: vec!["-f".into(), "/d/run/in.wav".into()], read_only: vec!["/opt/w".into()], work: "/d/run".into(), timeout: Duration::from_secs(5), stdout_cap: 10, file_cap: 99, memory_mb: 1, tasks_max: 1, threads: 4, masks: vec![("/opt/w/.netrc".into(), false), ("/opt/w/.aws".into(), true)] };
    let a = command_line(&j, Path::new("/usr/bin/prlimit"));
    assert_eq!(a[0], "bwrap");
    for f in ["--unshare-net", "--unshare-user", "--unshare-pid", "--clearenv", "--die-with-parent", "--new-session"] {
        assert!(a.iter().any(|x| x == f), "{f}");
    }
    let s = a.join(" ");
    assert!(s.contains("--ro-bind /opt/w /opt/w") && s.contains("--bind /d/run /d/run") && s.contains("--setenv HOME /d/run"), "{s}");
    assert!(s.ends_with("/opt/w/bin/whisper-cli -f /d/run/in.wav"), "{s}");
    assert!(!a.iter().any(|x| x == "sh" || x == "-c" || x == "bash"), "no shell: {s}");
    // The limits, always, by absolute path (security review 1, SHOULD 5); the cpu seconds count every thread (SHOULD 6).
    assert!(s.contains("-- /usr/bin/prlimit --cpu=40 --fsize=99 --core=0 --nofile=4096 -- /opt/w/bin/whisper-cli"), "{s}");
    // Credential files inside a shown folder are hidden (NIT 19), after the folder is bound.
    let bind = s.find("--ro-bind /opt/w /opt/w").unwrap();
    assert!(s.find("--ro-bind /d/run/.masked-empty /opt/w/.netrc").is_some_and(|m| m > bind), "{s}");
    assert!(s.contains("--tmpfs /opt/w/.aws --remount-ro /opt/w/.aws"), "{s}");
}

#[test]
fn prlimit_is_looked_for_in_system_folders_only() {
    assert_eq!(prlimit_in(&["/nonexistent/prlimit"]), None, "missing: the run is refused, never run without limits");
    assert_eq!(prlimit_in(&["/nonexistent/prlimit", "/usr/bin/env"]), Some(PathBuf::from("/usr/bin/env")));
    assert!(prlimit_in(&["/usr/bin"]).is_none(), "a folder is not the program");
    assert!(NO_PRLIMIT.contains("prlimit"));
    assert_eq!(cpu_seconds(Duration::from_secs(300), 8), 2440);
    assert_eq!(cpu_seconds(Duration::from_secs(60), 0), 65, "at least one thread");
}

#[test]
fn the_scope_line_comes_from_the_shared_builder_with_the_command_unchanged() {
    let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let dollar = a(&["bwrap", "--", "/usr/bin/whisper-cli", "-f", "/home/x/$HOME/in.wav", "${PATH}", "$$"]);
    let line = scoped_line(dollar.clone(), "u", 1, 1);
    assert_eq!(line, crate::sandbox::scoped_as(dollar.clone(), "u", "KAgent local speech", 1, 1), "the shared builder, nothing added");
    assert_eq!(line[0], "systemd-run");
    assert!(line.ends_with(&dollar), "the command after -- is unchanged: {line:?}");
    let flags = line.iter().filter(|x| x.starts_with("--expand-environment")).count();
    let want = usize::from(crate::sandbox::sysrun::installed() == crate::sandbox::sysrun::Expand::Flag);
    assert_eq!(flags, want, "the flag at most once, as the installed systemd-run needs: {line:?}");
    if want == 1 {
        let dash = line.iter().position(|x| x == "--").unwrap();
        assert_eq!(line[dash - 1], crate::sandbox::sysrun::NO_EXPAND, "right before --");
    }
}
