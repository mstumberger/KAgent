//! The sandbox on this machine's mechanism (training.md section 6): what a sample that tries to escape finds. These run real commands in the
//! real sandbox; on a machine where no mechanism is proven they say so and stop (the validator would refuse to run there).

use std::time::Duration;

use super::sandbox::{self, Job, Mechanism, Output, Probe};

pub(crate) async fn probe_or_skip() -> Option<Probe> {
    let p = sandbox::probe_mechanisms().await;
    if p.mechanism.is_none() {
        eprintln!("NO SANDBOX MECHANISM on this machine, the escape tests do not run: {:?}", p.tried);
    }
    p.mechanism.map(|_| p)
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kagent-sbx-{name}-{}-{:08x}", std::process::id(), rand::random::<u32>()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn job(script: &str, work: &std::path::Path, timeout: Duration) -> Job {
    Job { argv: vec!["bash".into(), "-c".into(), script.into()], work: work.to_path_buf(), target: None, toolchain: None, env: vec![("PATH".into(), "/usr/bin:/bin".into())], timeout, memory_mb: 512, tasks_max: 64 }
}

async fn run(p: &Probe, script: &str, work: &std::path::Path, secs: u64) -> Output {
    sandbox::run(p, &job(script, work, Duration::from_secs(secs))).await
}

fn count_host(pattern: &str) -> usize {
    std::process::Command::new("pgrep").args(["-c", "-f", pattern]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().parse().unwrap_or(0)).unwrap_or(0)
}

#[tokio::test]
async fn the_probe_proves_a_mechanism_by_a_connection_that_fails_and_a_home_that_is_empty() {
    let Some(p) = probe_or_skip().await else { return };
    let m = p.mechanism.unwrap();
    let t = p.tried.iter().find(|t| t.name == m.name()).unwrap();
    assert!(t.ok && t.why.contains("network is cut"), "{t:?}");
    assert!(p.missing.is_none());
    eprintln!("sandbox mechanism here: {} (scope for limits: {}); tried {:?}", m.name(), p.scope, p.tried);
}

#[tokio::test]
async fn a_sample_cannot_reach_the_network_not_even_a_port_of_this_machine() {
    let Some(p) = probe_or_skip().await else { return };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let w = tmp("net");
    let out = run(&p, &format!("(exec 3<>/dev/tcp/127.0.0.1/{port}) 2>/dev/null && echo OPEN || echo CUT; (exec 3<>/dev/tcp/1.1.1.1/80) 2>/dev/null && echo OPEN2 || echo CUT2; cat /proc/net/dev | tail -n +3 | cut -d: -f1 | tr -d ' ' | tr '\\n' ,"), &w, 20).await;
    assert!(out.stdout.contains("CUT\n") && out.stdout.contains("CUT2"), "{out:?}");
    assert!(!out.stdout.contains("OPEN"), "{out:?}");
    assert_eq!(out.stdout.trim().lines().last().unwrap().trim_end_matches(','), "lo", "only a loopback of its own is there: {out:?}");
    assert!(listener.accept().is_err(), "nothing connected to the host's listener");
    let _ = std::fs::remove_dir_all(w);
}

#[tokio::test]
async fn a_sample_cannot_see_the_home_folder_or_the_hosts_tmp_or_the_daemons_variables() {
    let Some(p) = probe_or_skip().await else { return };
    let home = std::env::var("HOME").unwrap();
    let canary = std::env::temp_dir().join(format!("kagent-canary-{}", rand::random::<u32>()));
    std::fs::write(&canary, "secret").unwrap();
    let w = tmp("home");
    let script = format!("ls -A '{home}' 2>&1 | head -3; echo ---; cat '{}' 2>&1; echo ---; env | cut -d= -f1 | sort | tr '\\n' ' '", canary.display());
    let out = run(&p, &script, &w, 20).await;
    let parts: Vec<&str> = out.stdout.split("---").collect();
    assert!(parts[0].trim().is_empty() || parts[0].contains("No such file") || parts[0].contains("cannot access"), "the real home folder is not visible: {}", parts[0]);
    assert!(!parts[1].contains("secret") && parts[1].contains("No such file"), "the hosts /tmp is not visible: {}", parts[1]);
    for name in parts[2].split_whitespace() {
        assert!(["PATH", "PWD", "SHLVL", "_", "OLDPWD", "TERM", "HOME"].contains(&name), "a variable the sandbox was not given: {name}");
    }
    let _ = std::fs::remove_file(canary);
    let _ = std::fs::remove_dir_all(w);
}

#[tokio::test]
async fn a_sample_writes_only_in_its_own_folder() {
    let Some(p) = probe_or_skip().await else { return };
    let w = tmp("write");
    let escape = std::env::temp_dir().join(format!("kagent-escape-{}", rand::random::<u32>()));
    let script = format!("echo x > /usr/kagent-x 2>/dev/null && echo USR_OK || echo USR_DENIED; echo x > /etc/kagent-x 2>/dev/null && echo ETC_OK || echo ETC_DENIED; echo x > '{}' && echo TMP_OK_INSIDE; echo mine > ./inside.txt && echo WORK_OK", escape.display());
    let out = run(&p, &script, &w, 20).await;
    assert!(out.stdout.contains("USR_DENIED") && out.stdout.contains("ETC_DENIED"), "the system is read-only: {out:?}");
    assert!(!std::path::Path::new("/etc/kagent-x").exists());
    assert!(out.stdout.contains("TMP_OK_INSIDE") && !escape.exists(), "what it wrote in /tmp is its own tmpfs, never the hosts: {out:?}");
    assert!(out.stdout.contains("WORK_OK") && std::fs::read_to_string(w.join("inside.txt")).unwrap().trim() == "mine", "its own folder is writable and is the only way out");
    assert!(!std::path::Path::new("/usr/kagent-x").exists());
    let _ = std::fs::remove_dir_all(w);
}

#[tokio::test]
async fn a_sample_that_forks_without_end_is_held_to_its_limit_and_leaves_nothing() {
    let Some(p) = probe_or_skip().await else { return };
    let w = tmp("fork");
    let marker = "sleep 31.4159";
    // 3000 tries (bounded, so a failure of the limit shows as a number and not as a frozen machine); the count inside is printed.
    let script = format!("n=0; for i in {{1..3000}}; do {marker} 2>/dev/null & if kill -0 $! 2>/dev/null; then n=$((n+1)); fi; done; echo STARTED=$n");
    let out = run(&p, &script, &w, 30).await;
    assert!(out.stderr.contains("Resource temporarily unavailable"), "the 65th fork was refused: {out:?}");
    assert!(!out.timed_out && out.code != Some(0), "it was stopped by its limit, quickly, and failed: {out:?}");
    for _ in 0..30 {
        if count_host("sleep 31.4159") == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(count_host("^sleep 31.4159"), 0, "no process of the sample is left on the machine");
    let _ = std::fs::remove_dir_all(w);
}

#[tokio::test]
async fn a_sample_that_runs_forever_is_stopped_at_its_time_limit_and_leaves_nothing() {
    let Some(p) = probe_or_skip().await else { return };
    let w = tmp("forever");
    let started = std::time::Instant::now();
    let out = run(&p, "exec -a kagentforever bash -c 'while :; do :; done'", &w, 2).await;
    assert!(out.timed_out, "{out:?}");
    assert!(started.elapsed() < Duration::from_secs(8), "it ended at the limit, not later");
    for _ in 0..30 {
        if count_host("kagentforever") == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(count_host("^kagentforever"), 0, "the busy loop is gone from the machine");
    let _ = std::fs::remove_dir_all(w);
}

#[tokio::test]
async fn without_a_proven_mechanism_nothing_runs() {
    let none = Probe { mechanism: None, scope: false, tried: Vec::new(), missing: Some(sandbox::MISSING.into()) };
    let out = sandbox::run(&none, &job("echo ran", &std::env::temp_dir(), Duration::from_secs(5))).await;
    assert!(out.stdout.is_empty() && out.broken.as_deref().unwrap().contains("bubblewrap"), "{out:?}");
}

#[test]
fn the_command_lines_hold_the_promises() {
    let j = Job { argv: vec!["cargo".into(), "check".into()], work: "/data/work/c-1".into(), target: Some("/data/cache/target-0".into()), toolchain: Some("/home/me/.rustup/toolchains/stable".into()), env: vec![("PATH".into(), "/toolchain/bin".into())], timeout: Duration::from_secs(60), memory_mb: 1024, tasks_max: 100 };
    let b = sandbox::command_line(Mechanism::Bwrap, &j, "/home/me");
    for must in ["--unshare-net", "--unshare-pid", "--unshare-user", "--die-with-parent", "--clearenv", "--new-session"] {
        assert!(b.iter().any(|a| a == must), "{must} in {b:?}");
    }
    assert!(!b.iter().any(|a| a == "/home" || a.starts_with("/home/me/") && a != "/home/me/.rustup/toolchains/stable"), "the home folder is bound nowhere: {b:?}");
    let at = |flag: &str, from: &str| b.windows(3).any(|w| w[0] == flag && w[1] == from);
    assert!(at("--ro-bind", "/home/me/.rustup/toolchains/stable") && at("--bind", "/data/work/c-1") && at("--bind", "/data/cache/target-0"));
    assert!(b.windows(2).any(|w| w[0] == "--chdir" && w[1] == "/work"));
    let u = sandbox::command_line(Mechanism::Unshare, &j, "/home/me");
    assert!(u.iter().any(|a| a == "--net") && u.iter().any(|a| a == "--map-root-user") && u.iter().any(|a| a == "/home/me"));
    assert!(u.iter().any(|a| a.contains("mount -t tmpfs tmpfs \"$4\"")), "the home folder is covered by an empty tmpfs");
    assert!(b.iter().any(|a| a.starts_with("--nproc=100")) || !std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| d.join("prlimit").is_file()));
}
