//! System update and upgrade (priv-ops.md section 6) against a fake system, and one real
//! child run of harmless programs for the environment, the time limit and the stop flag.
//! The outputs of update, upgrade and simulation below are written from documentation,
//! not recorded (no root and no package manager were run).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use kagent_priv::ops::handle;
use kagent_priv::system::{Flow, RunOutput, System, Watch, CHILD_ENV};
use kagent_priv::upgrade::{classify, Kind, Progress};
use kagent_priv::pkg::Pm;
use serde_json::{json, Value};

/// From documentation, not recorded: `apt-get -s -q upgrade` on Ubuntu 24.04.
const APT_SIM: &str = "NOTE: This is only a simulation!\n      apt-get needs root privileges for real execution.\nReading package lists...\nBuilding dependency tree...\nReading state information...\nCalculating upgrade...\nThe following packages have been kept back:\n  linux-generic linux-headers-generic\nThe following packages will be upgraded:\n  htop openssl\n2 upgraded, 0 newly installed, 0 to remove and 2 not upgraded.\nInst openssl [3.0.13-0ubuntu3.4] (3.0.13-0ubuntu3.5 Ubuntu:24.04/noble-security [amd64])\nInst htop [3.3.0-3] (3.3.0-4 Ubuntu:24.04/noble-updates [amd64])\nConf openssl (3.0.13-0ubuntu3.5 Ubuntu:24.04/noble-security [amd64])\nConf htop (3.3.0-4 Ubuntu:24.04/noble-updates [amd64])\n";
/// From documentation, not recorded: `apt-get -y -q ... upgrade`.
const APT_RUN: &str = "Reading package lists...\nBuilding dependency tree...\nCalculating upgrade...\nThe following packages will be upgraded:\n  htop openssl\n2 upgraded, 0 newly installed, 0 to remove and 2 not upgraded.\nNeed to get 1,234 kB of archives.\nGet:1 http://archive.ubuntu.com/ubuntu noble-security/main amd64 openssl amd64 3.0.13-0ubuntu3.5 [1,000 kB]\nGet:2 http://archive.ubuntu.com/ubuntu noble-updates/main amd64 htop amd64 3.3.0-4 [234 kB]\nFetched 1,234 kB in 1s (1,234 kB/s)\n(Reading database ... 123456 files and directories currently installed.)\nPreparing to unpack .../openssl_3.0.13-0ubuntu3.5_amd64.deb ...\nUnpacking openssl (3.0.13-0ubuntu3.5) over (3.0.13-0ubuntu3.4) ...\nSetting up openssl (3.0.13-0ubuntu3.5) ...\nProcessing triggers for man-db (2.12.0-4build2) ...\n";
/// From documentation, not recorded: dnf4 `--assumeno upgrade`.
const DNF_SIM: &str = "Last metadata expiration check: 0:12:34 ago on Sat 05 Dec 2026 10:00:00 AM UTC.\nDependencies resolved.\n================================================================================\n Package          Arch      Version              Repository          Size\n================================================================================\nUpgrading:\n curl             x86_64    8.21.0-9.fc45        updates            300 k\n libcurl          x86_64    8.21.0-9.fc45        updates            350 k\n\nTransaction Summary\n================================================================================\nUpgrade  2 Packages\n\nTotal download size: 650 k\nOperation aborted.\n";
const DNF_SIM_REMOVES: &str = "Dependencies resolved.\nUpgrading:\n curl             x86_64    8.21.0-9.fc45        updates            300 k\nRemoving dependent packages:\n oldtool          x86_64    1.0-1.fc44           @System            1 M\n\nTransaction Summary\nOperation aborted.\n";

#[derive(Default)]
struct Fake {
    files: BTreeMap<PathBuf, String>,
    dirs: BTreeSet<PathBuf>,
    runs: Vec<Vec<String>>,
    limits: Vec<Duration>,
    stdout_for: Vec<(String, String)>,
    exit_for: Vec<(String, i32)>,
    emitted: Vec<String>,
    /// The owner asks to stop after this many lines of a watched run.
    stop_after: Option<usize>,
    timed_out_for: Option<String>,
}

impl Fake {
    fn apt() -> Self {
        let mut f = Self::default();
        f.files.insert("/etc/os-release".into(), "ID=ubuntu\nID_LIKE=debian\n".into());
        f.files.insert("/usr/bin/apt-get".into(), String::new());
        f
    }
    fn dnf() -> Self {
        let mut f = Self::default();
        f.files.insert("/etc/os-release".into(), "ID=fedora\n".into());
        f.files.insert("/usr/bin/dnf".into(), String::new());
        f
    }
    fn pacman() -> Self {
        let mut f = Self::default();
        f.files.insert("/etc/os-release".into(), "ID=arch\n".into());
        f.files.insert("/usr/bin/pacman".into(), String::new());
        f
    }
    fn reply(mut self, argv_contains: &str, out: &str) -> Self {
        self.stdout_for.push((argv_contains.into(), out.into()));
        self
    }
    fn exit(mut self, argv_contains: &str, code: i32) -> Self {
        self.exit_for.push((argv_contains.into(), code));
        self
    }
}

impl System for Fake {
    fn read(&self, p: &Path) -> Option<String> {
        self.files.get(p).cloned()
    }
    fn exists(&self, p: &Path) -> bool {
        self.files.contains_key(p) || self.dirs.contains(p)
    }
    fn canonicalize(&self, p: &Path) -> Option<PathBuf> {
        self.exists(p).then(|| p.to_path_buf())
    }
    fn is_symlink(&self, _p: &Path) -> bool {
        false
    }
    fn write(&mut self, p: &Path, c: &str, _mode: u32) -> std::io::Result<()> {
        self.files.insert(p.to_path_buf(), c.into());
        Ok(())
    }
    fn remove(&mut self, p: &Path) -> std::io::Result<()> {
        self.files.remove(p);
        Ok(())
    }
    fn run(&mut self, argv: &[String], t: Duration) -> RunOutput {
        self.runs.push(argv.to_vec());
        self.limits.push(t);
        let joined = argv.join(" ");
        let stdout = self.stdout_for.iter().find(|(k, _)| joined.contains(k.as_str())).map(|(_, v)| v.clone()).unwrap_or_default();
        let exit = self.exit_for.iter().find(|(k, _)| joined.contains(k.as_str())).map(|(_, c)| *c).unwrap_or(0);
        let timed_out = self.timed_out_for.as_deref().is_some_and(|k| joined.contains(k));
        RunOutput { exit: if timed_out { None } else { Some(exit) }, stdout, timed_out, ..Default::default() }
    }
    fn kill(&mut self, _pid: i32, _sig: &str) -> Result<(), String> {
        Ok(())
    }
    fn caller_home(&self) -> Option<PathBuf> {
        Some("/home/u".into())
    }
    fn now_stamp(&self) -> String {
        "1700000000".into()
    }
    fn run_lines(&mut self, argv: &[String], timeout: Duration, w: &mut dyn Watch) -> RunOutput {
        let mut out = self.run(argv, timeout);
        for (i, l) in out.stdout.clone().lines().enumerate() {
            let mut flow = w.line(l);
            if self.stop_after == Some(i + 1) {
                flow = w.stop_requested();
            }
            let lines = w.drain();
            self.emitted.extend(lines);
            if flow == Flow::Stop {
                out.exit = None;
                break;
            }
        }
        out
    }
    fn pid(&self) -> u32 {
        4242
    }
}

fn go(sys: &mut Fake, req: Value) -> Value {
    serde_json::to_value(handle(&req.to_string(), sys)).unwrap()
}

fn code(v: &Value) -> &str {
    v["code"].as_str().unwrap_or("")
}

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_exact_commands_per_package_manager() {
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM).reply("-y -q", APT_RUN);
    assert!(go(&mut s, json!({"op": "package_update"}))["ok"].as_bool().unwrap());
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert!(r["ok"].as_bool().unwrap(), "{r}");
    assert_eq!(s.runs, vec![
        argv(&["/usr/bin/apt-get", "-q", "update"]),
        argv(&["/usr/bin/apt-get", "-s", "-q", "upgrade"]),
        argv(&["/usr/bin/apt-get", "-y", "-q", "-o", "Dpkg::Options::=--force-confdef", "-o", "Dpkg::Options::=--force-confold", "upgrade"]),
    ]);
    assert_eq!(s.limits, vec![Duration::from_secs(600), Duration::from_secs(180), Duration::from_secs(1800)]);
    assert_eq!(r["after"], "upgraded 2: openssl htop; held back 2: linux-generic linux-headers-generic");
    assert!(!s.files.contains_key(Path::new("/run/kagent-priv/package.json")), "the slot is given back");

    let mut s = Fake::dnf().reply("--assumeno upgrade", DNF_SIM).exit("--assumeno", 1);
    assert!(go(&mut s, json!({"op": "package_update"}))["ok"].as_bool().unwrap());
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert!(r["ok"].as_bool().unwrap(), "{r}");
    let r = go(&mut s, json!({"op": "package_upgrade", "securityOnly": true}));
    assert!(r["ok"].as_bool().unwrap(), "{r}");
    assert_eq!(s.runs, vec![
        argv(&["/usr/bin/dnf", "--refresh", "makecache"]),
        argv(&["/usr/bin/dnf", "--assumeno", "upgrade"]),
        argv(&["/usr/bin/dnf", "-y", "upgrade"]),
        argv(&["/usr/bin/dnf", "--assumeno", "upgrade", "--security"]),
        argv(&["/usr/bin/dnf", "-y", "upgrade", "--security"]),
    ]);

    // Arch: refused until checked on a real system (security review F4); the owner's command is printed.
    let mut s = Fake::pacman().reply("--print", "gpgme 2.3.1-1\nlibseccomp 2.6.2-1\n");
    assert_eq!(code(&go(&mut s, json!({"op": "package_update"}))), "unsupported", "no -Sy alone on Arch");
    for req in [json!({"op": "package_upgrade"}), json!({"op": "package_upgrade", "dryRun": true})] {
        let r = go(&mut s, req);
        assert_eq!(code(&r), "unsupported");
        assert!(r["message"].as_str().unwrap().ends_with("sudo pacman -Syu"));
    }
    assert!(s.runs.is_empty(), "nothing ran on Arch");
}

#[test]
fn only_the_fixed_shape_is_taken() {
    for bad in [
        json!({"op": "package_upgrade", "securityOnly": "true"}),
        json!({"op": "package_upgrade", "securityOnly": 1}),
        json!({"op": "package_upgrade", "packages": ["htop"]}),
        json!({"op": "package_upgrade", "args": ["--allow-downgrades"]}),
        json!({"op": "package_upgrade", "backend": "/tmp/evil"}),
        json!({"op": "package_upgrade", "-o": "APT::Get::AllowUnauthenticated=1"}),
        json!({"op": "package_update", "argv": ["dist-upgrade"]}),
        json!({"op": "package_update", "simulate": true}),
        json!({"op": "package_stop", "pid": 1}),
        json!({"op": "info", "path": "/etc/kagent"}),
        json!({"op": "package_dist_upgrade"}),
        json!({"op": "package", "action": "upgrade", "packages": ["htop"]}),
        json!({"op": "package", "action": "install", "packages": ["--force-yes"]}),
    ] {
        let mut s = Fake::apt();
        let r = go(&mut s, bad.clone());
        assert_eq!(code(&r), "invalid_input", "{bad} -> {r}");
        assert!(s.runs.is_empty(), "nothing ran for {bad}");
    }
    // securityOnly where the backend has no fixed form; no backend at all.
    for mut s in [Fake::apt(), Fake::pacman()] {
        assert_eq!(code(&go(&mut s, json!({"op": "package_upgrade", "securityOnly": true}))), "unsupported");
        assert!(s.runs.is_empty());
    }
    let mut none = Fake::default();
    assert_eq!(code(&go(&mut none, json!({"op": "package_upgrade"}))), "unsupported");
    assert_eq!(code(&go(&mut none, json!({"op": "package_update"}))), "unsupported");
    assert!(none.runs.is_empty());
}

#[test]
fn the_dry_run_is_the_simulation_only() {
    let mut s = Fake::dnf().reply("--assumeno upgrade", DNF_SIM).exit("--assumeno", 1);
    let r = go(&mut s, json!({"op": "package_upgrade", "dryRun": true}));
    assert!(r["ok"].as_bool().unwrap() && r["code"].is_null(), "dnf's exit 1 of --assumeno is a fine resolution: {r}");
    assert!(r["stdout"].as_str().unwrap().contains("Total download size: 650 k"));
    assert_eq!(s.runs.len(), 1);
    assert!(s.emitted.is_empty(), "a simulation writes no progress");
    let mut s = Fake::apt();
    assert_eq!(go(&mut s, json!({"op": "package_update", "dryRun": true}))["ok"], true);
    assert!(s.runs.is_empty(), "the dry run of update runs nothing");
    let mut s = Fake::dnf().reply("--assumeno", "Error: Failed to download metadata for repo 'updates'\n");
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert_eq!((r["ok"].as_bool(), code(&r)), (Some(false), "failed"));
    assert_eq!(s.runs.len(), 1, "a failed simulation stops before the upgrade");
}

#[test]
fn a_removal_is_refused_and_nothing_to_do_runs_nothing() {
    let mut s = Fake::dnf().reply("--assumeno", DNF_SIM_REMOVES);
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert_eq!(code(&r), "would_remove", "{r}");
    assert!(r["message"].as_str().unwrap().contains("oldtool"));
    assert_eq!(s.runs.len(), 1, "the upgrade did not run");
    let mut s = Fake::apt().reply("-s -q upgrade", "Reading package lists...\nCalculating upgrade...\nThe following packages have been kept back:\n  linux-generic\n0 upgraded, 0 newly installed, 0 to remove and 1 not upgraded.\n");
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert_eq!(r["after"], "nothing to upgrade; held back 1: linux-generic");
    assert_eq!(s.runs.len(), 1);
}

#[test]
fn one_package_operation_at_a_time_and_the_lock_of_another_program() {
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM);
    s.files.insert("/run/kagent-priv/package.json".into(), json!({"pid": 777, "op": "package_upgrade"}).to_string());
    s.dirs.insert("/proc/777".into());
    for req in [json!({"op": "package_upgrade"}), json!({"op": "package_update"}), json!({"op": "package", "action": "install", "packages": ["htop"]})] {
        let r = go(&mut s, req.clone());
        assert_eq!(code(&r), "busy", "{req}");
    }
    assert!(s.runs.iter().all(|a| a.contains(&"-s".to_string())), "only simulations ran: {:?}", s.runs);
    // A record of a helper that is gone does not hold the slot.
    s.dirs.remove(Path::new("/proc/777"));
    assert!(go(&mut s, json!({"op": "package_update"}))["ok"].as_bool().unwrap());

    let mut s = Fake::apt().reply("-q update", "E: Could not get lock /var/lib/apt/lists/lock. It is held by process 4321 (apt-get)\n").exit("-q update", 100);
    let r = go(&mut s, json!({"op": "package_update"}));
    assert_eq!(code(&r), "locked");
    assert!(r["message"].as_str().unwrap().contains("held by process 4321"));
    assert_eq!(s.runs.len(), 1, "not retried");
    // dnf would wait for the lock: it is stopped at the line.
    let mut s = Fake::dnf().reply("--assumeno", "Waiting for process with pid 999 to finish.\n");
    assert_eq!(code(&go(&mut s, json!({"op": "package_upgrade"}))), "locked");
}

#[test]
fn the_time_limit_names_the_repair_for_the_owner() {
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM);
    s.timed_out_for = Some("-y -q".into());
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert_eq!(code(&r), "timeout");
    assert!(r["message"].as_str().unwrap().contains("30 minutes") && r["message"].as_str().unwrap().contains("sudo dpkg --configure -a"), "{r}");
    assert!(r["after"].as_str().unwrap().starts_with("(not finished)"));
}

#[test]
fn progress_phases_and_stop_only_before_installing() {
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM).reply("-y -q", APT_RUN);
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert!(r["ok"].as_bool().unwrap());
    let ev: Vec<Value> = s.emitted.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
    let get = ev.iter().find(|e| e["progress"].as_str().unwrap().starts_with("Get:1")).unwrap();
    assert_eq!((get["phase"].as_str(), get["stoppable"].as_bool()), (Some("download"), Some(true)));
    let unpack = ev.iter().find(|e| e["progress"].as_str().unwrap().starts_with("Unpacking")).unwrap();
    assert_eq!((unpack["phase"].as_str(), unpack["stoppable"].as_bool()), (Some("install"), Some(false)));
    assert!(ev.iter().skip_while(|e| e["phase"] != "install").all(|e| e["stoppable"] == false), "never stoppable again once installing");

    // Stop while downloading: stopped, nothing installed.
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM).reply("-y -q", APT_RUN);
    s.stop_after = Some(8);
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert_eq!(code(&r), "stopped", "{r}");
    // Stop while installing: refused, the run goes on to its end.
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM).reply("-y -q", APT_RUN);
    s.stop_after = Some(13);
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert!(r["ok"].as_bool().unwrap(), "{r}");
    assert!(s.emitted.iter().any(|l| l.contains("cannot be stopped safely")));

    // An unknown line is not safe to stop at until a known download line comes.
    let mut w = Progress::new(Pm::Apt, false, true);
    w.line("Get:1 http://x a [1 kB]");
    assert!(w.stoppable());
    w.line("W: something unexpected");
    assert!(!w.stoppable());
    w.line("Get:2 http://x b [1 kB]");
    assert!(w.stoppable());
    assert_eq!(classify(Pm::Dnf, "  Upgrading        : curl-8.21.0-9.fc45.x86_64     1/4"), Kind::Install);
    assert_eq!(classify(Pm::Dnf, "[3/5] Upgrading curl-0:8.21.0-9.fc45.x86_64 100% |"), Kind::Install);
    assert_eq!(classify(Pm::Dnf, "(1/2): curl-8.21.0-9.fc45.x86_64.rpm   1.2 MB/s | 300 kB  00:00"), Kind::Download);
    assert_eq!(classify(Pm::Pacman, "(1/2) upgrading gpgme"), Kind::Install);
    assert_eq!(classify(Pm::Pacman, " gpgme-2.3.1-1-x86_64 downloading..."), Kind::Download);
}

#[test]
fn stop_and_info() {
    let mut s = Fake::apt();
    assert_eq!(code(&go(&mut s, json!({"op": "package_stop"}))), "not_allowed", "nothing runs");
    s.files.insert("/run/kagent-priv/package.json".into(), json!({"pid": 777, "op": "package_upgrade"}).to_string());
    s.dirs.insert("/proc/777".into());
    assert!(go(&mut s, json!({"op": "package_stop"}))["ok"].as_bool().unwrap());
    assert!(s.files.contains_key(Path::new("/run/kagent-priv/stop")));
    let r = go(&mut s, json!({"op": "info"}));
    assert_eq!(r["info"]["api"], 3);
    assert!(r["info"]["ops"].as_array().unwrap().iter().any(|o| o == "net_capture"));
    assert_eq!(r["info"]["rootShell"], false);
    assert!(r["info"]["ops"].as_array().unwrap().iter().any(|o| o == "package_upgrade"));
    s.files.insert("/etc/kagent/allow-root-shell".into(), String::new());
    assert_eq!(go(&mut s, json!({"op": "info"}))["info"]["rootShell"], true);
    assert!(s.runs.is_empty());
}

/// The agent cannot switch the root shell on through the helper, nor replace the helper.
#[test]
fn the_gate_and_the_helper_are_not_writable_through_the_helper() {
    let mut s = Fake::apt();
    for path in ["/etc/kagent/allow-root-shell", "/usr/local/libexec/kagent-priv", "/etc/sudoers.d/kagent", "/etc/kagent/../kagent/allow-root-shell"] {
        let r = go(&mut s, json!({"op": "write_file", "path": path, "content": "x"}));
        assert_eq!(code(&r), "not_allowed", "{path}");
    }
    assert_eq!(code(&go(&mut s, json!({"op": "shell_root", "command": "touch /etc/kagent/allow-root-shell"}))), "not_allowed", "the shell itself is off");
    assert!(s.files.keys().all(|k| !k.starts_with("/etc/kagent")));
}

// ------------------------------------------------------------- a real child, harmless programs

struct Collect(Vec<String>, Option<usize>);

impl Watch for Collect {
    fn line(&mut self, line: &str) -> Flow {
        self.0.push(line.to_string());
        Flow::Go
    }
    fn stop_requested(&mut self) -> Flow {
        self.1 = Some(self.0.len());
        Flow::Stop
    }
    fn drain(&mut self) -> Vec<String> {
        Vec::new()
    }
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kagent-priv-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_child_gets_the_fixed_environment_and_nothing_else() {
    std::env::set_var("KAGENT_TEST_SECRET", "must-not-pass");
    let mut w = Collect(Vec::new(), None);
    let out = kagent_priv::stream::run_lines(&argv(&["/usr/bin/env"]), Duration::from_secs(10), &mut w, Path::new("/nonexistent/stop"));
    assert_eq!(out.exit, Some(0));
    let got: BTreeSet<String> = w.0.iter().cloned().collect();
    let want: BTreeSet<String> = CHILD_ENV.iter().map(|(k, v)| format!("{k}={v}")).collect();
    assert_eq!(got, want);
    // A fake program records its argv: exactly what the helper gave.
    let dir = scratch("argv");
    let fake = dir.join("apt-get");
    std::fs::write(&fake, "#!/bin/sh\nfor a in \"$@\"; do printf '[%s]\\n' \"$a\"; done\n").unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut w = Collect(Vec::new(), None);
    let mut a = vec![fake.display().to_string()];
    a.extend(argv(&["-y", "-q", "-o", "Dpkg::Options::=--force-confdef", "upgrade"]));
    kagent_priv::stream::run_lines(&a, Duration::from_secs(10), &mut w, Path::new("/nonexistent/stop"));
    assert_eq!(w.0, vec!["[-y]", "[-q]", "[-o]", "[Dpkg::Options::=--force-confdef]", "[upgrade]"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_limit_kills_the_group_and_the_stop_flag_is_heard() {
    let dir = scratch("limit");
    let pidfile = dir.join("pid");
    // The program's own child is in the same group and goes too.
    let cmd = format!("sleep 30 & echo $! > {}; echo started; wait", pidfile.display());
    let mut w = Collect(Vec::new(), None);
    let t = std::time::Instant::now();
    let out = kagent_priv::stream::run_lines(&argv(&["/bin/sh", "-c", &cmd]), Duration::from_millis(400), &mut w, Path::new("/nonexistent/stop"));
    assert!(out.timed_out && t.elapsed() < Duration::from_secs(10));
    let pid = std::fs::read_to_string(&pidfile).unwrap().trim().to_string();
    std::thread::sleep(Duration::from_millis(200));
    let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    assert!(state.is_empty() || state.contains(") Z "), "the grandchild was killed: {state}");

    // A child that never stops printing is still stopped at the limit (security review F5).
    let mut w = Collect(Vec::new(), None);
    let t = std::time::Instant::now();
    let out = kagent_priv::stream::run_lines(&argv(&["/bin/sh", "-c", "while :; do echo line; done"]), Duration::from_millis(500), &mut w, Path::new("/nonexistent/stop"));
    assert!(out.timed_out && t.elapsed() < Duration::from_secs(10), "the limit holds while lines stream");
    let flag = dir.join("stop");
    std::fs::write(&flag, "stop").unwrap();
    let mut w = Collect(Vec::new(), None);
    let out = kagent_priv::stream::run_lines(&argv(&["/bin/sh", "-c", "while :; do echo line; done"]), Duration::from_secs(20), &mut w, &flag);
    assert!(!out.timed_out && w.1.is_some(), "the stop flag is heard while lines stream");
    std::fs::write(&flag, "stop").unwrap();
    let mut w = Collect(Vec::new(), None);
    let out = kagent_priv::stream::run_lines(&argv(&["/bin/sh", "-c", "echo one; sleep 30"]), Duration::from_secs(20), &mut w, &flag);
    assert!(!out.timed_out && out.exit.is_none(), "stopped, not timed out");
    assert!(w.1.is_some() && !flag.exists(), "the flag was taken");
    std::fs::remove_dir_all(&dir).unwrap();
}
