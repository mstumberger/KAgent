//! System update and upgrade (priv-ops.md section 6): fixed argv per package manager,
//! the simulation first, one package operation at a time, progress lines with the phase,
//! stop only while nothing is being installed, and `info`.

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use crate::ops::{argv, fail, Fail, Response};
use crate::pkg::{detect, Pm};
use crate::system::{Flow, RunOutput, System, Watch, STOP_FLAG};

pub const STATE: &str = "/run/kagent-priv/package.json";
pub const UPDATE_LIMIT: Duration = Duration::from_secs(600);
pub const SIMULATE_LIMIT: Duration = Duration::from_secs(180);
pub const UPGRADE_LIMIT: Duration = Duration::from_secs(1800);
/// What `info` says (priv-ops.md section 6.7): 3 is API 2 plus `net_capture` (section 9).
pub const API: u32 = 3;
pub const OPS: &[&str] = &[
    "sysctl_set", "modprobe", "modprobe_conf", "systemctl", "package", "write_file", "read_root", "kill", "smartctl", "firewall_status", "bpftrace", "shell_root",
    "package_update", "package_upgrade", "package_stop", "info", "net_capture",
];
const MAX_PROGRESS: usize = 4000;
/// What an Arch system gets instead of an upgrade (priv-ops.md section 6.2).
pub const PACMAN_BY_HAND: &str = "KAgent does not upgrade Arch yet: pacman's --noconfirm may replace or remove packages and it was not checked on a real system. The owner runs it in a terminal: sudo pacman -Syu";
const ROOT_SHELL_FLAG: &str = "/etc/kagent/allow-root-shell";

pub fn update_argv(pm: Pm) -> Option<Vec<String>> {
    match pm {
        Pm::Apt => Some(argv(&["/usr/bin/apt-get", "-q", "update"])),
        Pm::Dnf => Some(argv(&["/usr/bin/dnf", "--refresh", "makecache"])),
        // Refreshing alone makes a later install a partial upgrade on Arch.
        Pm::Pacman => None,
    }
}

pub fn simulate_argv(pm: Pm, security_only: bool) -> Option<Vec<String>> {
    match (pm, security_only) {
        (Pm::Apt, false) => Some(argv(&["/usr/bin/apt-get", "-s", "-q", "upgrade"])),
        (Pm::Dnf, false) => Some(argv(&["/usr/bin/dnf", "--assumeno", "upgrade"])),
        (Pm::Dnf, true) => Some(argv(&["/usr/bin/dnf", "--assumeno", "upgrade", "--security"])),
        _ => None,
    }
}

pub fn upgrade_argv(pm: Pm, security_only: bool) -> Option<Vec<String>> {
    match (pm, security_only) {
        (Pm::Apt, false) => Some(argv(&["/usr/bin/apt-get", "-y", "-q", "-o", "Dpkg::Options::=--force-confdef", "-o", "Dpkg::Options::=--force-confold", "upgrade"])),
        (Pm::Dnf, false) => Some(argv(&["/usr/bin/dnf", "-y", "upgrade"])),
        (Pm::Dnf, true) => Some(argv(&["/usr/bin/dnf", "-y", "upgrade", "--security"])),
        // pacman: refused until checked on a real Arch system (priv-ops.md section 6.2): `--noconfirm` may replace or
        // remove packages, and the simulation would be made on stale lists.
        _ => None,
    }
}

/// What one output line says about where the run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Prepare,
    Download,
    Install,
    /// Blank or indented (a list, a table row): changes nothing.
    Neutral,
    /// Not known: not safe to stop until a known download line comes.
    Unknown,
}

pub fn classify(pm: Pm, line: &str) -> Kind {
    let t = line.trim();
    let starts = |ps: &[&str]| ps.iter().any(|p| t.starts_with(p));
    match pm {
        Pm::Apt => {
            if starts(&["Preparing to unpack", "Unpacking ", "Setting up ", "Processing triggers", "Selecting previously", "(Reading database", "Removing ", "Running hooks", "Configuring "]) {
                Kind::Install
            } else if starts(&["Get:", "Hit:", "Ign:", "Err:", "Fetched "]) {
                Kind::Download
            } else if starts(&["Reading package lists", "Building dependency tree", "Reading state information", "Calculating upgrade", "The following ", "Need to get", "After this operation", "0 upgraded", "NOTE: This is only a simulation"]) || t.contains(" upgraded, ") {
                Kind::Prepare
            } else if t.is_empty() || line.starts_with(' ') {
                Kind::Neutral
            } else {
                Kind::Unknown
            }
        }
        // A rule of a table (dnf, pacman) says nothing.
        _ if !t.is_empty() && t.chars().all(|c| c == '=' || c == '-') => Kind::Neutral,
        Pm::Dnf => {
            let first = t.split_whitespace().next().unwrap_or("");
            let after_bracket = t.strip_prefix('[').and_then(|r| r.split_once("] ")).map(|(_, rest)| rest).unwrap_or("");
            let install_word = |w: &str| ["Preparing", "Upgrading", "Upgraded", "Cleanup", "Verifying", "Installing", "Erasing", "Obsoleting", "Removing", "Running"].contains(&w);
            if starts(&["Running transaction", "Running scriptlet", ">>> Running"]) || (t.contains(" : ") && install_word(first)) || ["Verify", "Prepare", "Upgrading", "Installing", "Removing", "Erasing", "Cleanup", "Running"].iter().any(|w| after_bracket.starts_with(w)) {
                Kind::Install
            } else if starts(&["Downloading Packages", "Total "]) || (t.starts_with('(') && t.contains("):")) || (t.starts_with('[') && t.contains('|')) {
                Kind::Download
            } else if starts(&["Last metadata expiration", "Dependencies resolved", "Transaction Summary", "Upgrade ", "Total download size", "Total size of inbound", "Updating and loading repositories", "Repositories loaded", "Package ", "Upgrading:", "Installing", "Is this ok", "Transaction Summary", "Nothing to do", "Metadata cache created", "Operation aborted"]) {
                Kind::Prepare
            } else if t.is_empty() || line.starts_with(' ') {
                Kind::Neutral
            } else {
                Kind::Unknown
            }
        }
        Pm::Pacman => {
            if starts(&["checking keys", "checking package integrity", "loading package files", "checking for file conflicts", "checking available disk space", ":: Processing package changes", ":: Running post-transaction hooks", ":: Running pre-transaction hooks"]) || t.contains(" upgrading ") || t.contains(" installing ") || t.starts_with("upgrading ") || t.starts_with("installing ") {
                Kind::Install
            } else if t.contains("downloading") || starts(&[":: Synchronizing package databases", ":: Retrieving packages"]) {
                Kind::Download
            } else if starts(&[":: Starting full system upgrade", "resolving dependencies", "looking for conflicting packages", "Packages (", "Total Download Size", "Total Installed Size", "Net Upgrade Size", ":: Proceed with installation", "there is nothing to do"]) {
                Kind::Prepare
            } else if t.is_empty() || line.starts_with(' ') {
                Kind::Neutral
            } else {
                Kind::Unknown
            }
        }
    }
}

/// Another package program holds the lock (priv-ops.md section 6.4).
pub fn lock_line(line: &str) -> bool {
    ["Could not get lock", "Unable to acquire the dpkg frontend lock", "Unable to lock directory", "Waiting for process with pid", "Failed to obtain rpm transaction lock", "unable to lock database", "could not lock database"].iter().any(|m| line.contains(m))
}

/// dnf would remove packages: the sections that list removals (priv-ops.md section 6.1).
pub fn removals(pm: Pm, sim: &str) -> Vec<String> {
    if pm != Pm::Dnf {
        return Vec::new();
    }
    let heads = ["Removing:", "Removing dependent packages:", "Removing unused dependencies:", "Erasing:", "Obsoleting:"];
    let mut out = Vec::new();
    let mut inside = false;
    for l in sim.lines() {
        let t = l.trim();
        if heads.contains(&t) {
            inside = true;
            continue;
        }
        if inside {
            if l.starts_with(' ') && !t.is_empty() && !t.starts_with("replacing") {
                out.extend(t.split_whitespace().next().map(String::from));
            } else {
                inside = false;
            }
        }
    }
    out
}

/// The names the simulation would upgrade (for `after`).
pub fn upgraded_names(pm: Pm, sim: &str) -> Vec<String> {
    match pm {
        Pm::Apt => sim.lines().filter_map(|l| l.strip_prefix("Inst ")).filter_map(|l| l.split_whitespace().next().map(String::from)).collect(),
        Pm::Pacman => sim.lines().filter(|l| !l.starts_with(':') && l.split_whitespace().count() == 2).filter_map(|l| l.split_whitespace().next().map(String::from)).collect(),
        Pm::Dnf => {
            let mut out = Vec::new();
            let mut inside = false;
            for l in sim.lines() {
                let t = l.trim();
                if t == "Upgrading:" || t == "Installing:" || t == "Installing dependencies:" || t == "Installing weak dependencies:" {
                    inside = true;
                    continue;
                }
                if inside {
                    if l.starts_with(' ') && t.split_whitespace().count() >= 4 && !t.starts_with("replacing") {
                        out.extend(t.split_whitespace().next().map(String::from));
                    } else if !l.starts_with(' ') || t.is_empty() {
                        inside = false;
                    }
                }
            }
            out
        }
    }
}

/// apt's kept-back list: the indented names after "The following packages have been kept back:".
pub fn held_back(pm: Pm, sim: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for l in sim.lines() {
        let t = l.trim();
        if (pm == Pm::Apt && t.starts_with("The following packages have been kept back")) || (pm == Pm::Dnf && (t.starts_with("Skipping packages") || t.starts_with("Skipping packages with"))) {
            inside = true;
            continue;
        }
        if inside {
            if l.starts_with(' ') && !t.is_empty() {
                out.extend(if pm == Pm::Apt { t.split_whitespace().map(String::from).collect::<Vec<_>>() } else { t.split_whitespace().next().map(String::from).into_iter().collect() });
            } else {
                inside = false;
            }
        }
    }
    out
}

fn simulation_failed(pm: Pm, sim: &RunOutput) -> bool {
    let text = format!("{}\n{}", sim.stdout, sim.stderr);
    sim.timed_out
        || match pm {
            Pm::Apt => !sim.ok(),
            Pm::Dnf => ["Error:", "Problem:", "Failed to resolve"].iter().any(|m| text.contains(m)),
            Pm::Pacman => text.lines().any(|l| l.starts_with("error:")) || sim.exit.is_some_and(|c| c != 0),
        }
}

fn nothing_to_upgrade(pm: Pm, sim: &str) -> bool {
    upgraded_names(pm, sim).is_empty() && (pm != Pm::Pacman || !sim.lines().any(|l| l.split_whitespace().count() == 2))
}

/// Watches a run: the phase, whether stopping is safe, the lock, progress lines.
pub struct Progress {
    pm: Pm,
    install_started: bool,
    stoppable: bool,
    phase: &'static str,
    /// The run installs nothing (`package_update`): stoppable all along.
    refresh_only: bool,
    /// Progress lines are written (not for a simulation).
    emit: bool,
    pending: Vec<String>,
    sent: usize,
    pub locked: Option<String>,
    pub stopped: bool,
}

impl Progress {
    pub fn new(pm: Pm, refresh_only: bool, emit: bool) -> Self {
        Self { pm, install_started: false, stoppable: true, phase: "prepare", refresh_only, emit, pending: Vec::new(), sent: 0, locked: None, stopped: false }
    }

    pub fn stoppable(&self) -> bool {
        self.stoppable
    }

    fn push(&mut self, text: &str, phase_changed: bool) {
        if !self.emit || (self.sent >= MAX_PROGRESS && !phase_changed) {
            return;
        }
        let text: String = text.chars().take(300).collect();
        self.pending.push(json!({"progress": text, "phase": self.phase, "stoppable": self.stoppable}).to_string());
        self.sent += 1;
    }
}

impl Watch for Progress {
    fn line(&mut self, line: &str) -> Flow {
        if lock_line(line) {
            self.locked = Some(line.trim().chars().take(300).collect());
            self.push(line, true);
            // Nothing was installed yet: a lock is met before the transaction.
            return if self.install_started { Flow::Go } else { Flow::Stop };
        }
        let before = (self.phase, self.stoppable);
        match classify(self.pm, line) {
            Kind::Install if !self.refresh_only => {
                self.install_started = true;
                self.phase = "install";
                self.stoppable = false;
            }
            Kind::Download if !self.install_started => {
                self.phase = "download";
                self.stoppable = true;
            }
            Kind::Prepare if !self.install_started => self.stoppable = true,
            Kind::Unknown if !self.refresh_only => self.stoppable = false,
            _ => {}
        }
        if self.refresh_only {
            self.stoppable = true;
        }
        let changed = before != (self.phase, self.stoppable);
        if !line.trim().is_empty() {
            self.push(line, changed);
        }
        Flow::Go
    }

    fn stop_requested(&mut self) -> Flow {
        if self.stoppable && !self.install_started {
            self.stopped = true;
            self.push("stop requested: stopping", true);
            Flow::Stop
        } else {
            self.push("stop requested: installing, cannot be stopped safely; it goes on", true);
            Flow::Go
        }
    }

    fn drain(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending)
    }
}

/// The recorded package operation still runs (one at a time, section 6.4).
fn busy(sys: &dyn System) -> Option<String> {
    let state: Value = serde_json::from_str(&sys.read(Path::new(STATE))?).ok()?;
    let pid = state.get("pid").and_then(Value::as_u64)?;
    (pid as u32 != sys.pid() && sys.exists(Path::new(&format!("/proc/{pid}")))).then(|| state.get("op").and_then(Value::as_str).unwrap_or("package").to_string())
}

/// Hold the one-at-a-time slot for `op` while `f` runs.
pub(crate) fn exclusive<T>(sys: &mut dyn System, op: &str, f: impl FnOnce(&mut dyn System) -> Result<T, Fail>) -> Result<T, Fail> {
    if let Some(other) = busy(&*sys) {
        return fail("busy", format!("another package operation runs ({other}): one at a time"));
    }
    let _ = sys.write(Path::new(STATE), &json!({"pid": sys.pid(), "op": op}).to_string(), 0o600);
    let _ = sys.remove(Path::new(STOP_FLAG));
    let r = f(sys);
    let _ = sys.remove(Path::new(STOP_FLAG));
    let _ = sys.remove(Path::new(STATE));
    r
}

fn repair_hint(pm: Pm) -> &'static str {
    match pm {
        Pm::Apt => "the package system may be half configured: run `sudo dpkg --configure -a` in a terminal",
        Pm::Dnf => "check it with `sudo dnf check` in a terminal",
        Pm::Pacman => "check it with `sudo pacman -Dk` in a terminal",
    }
}

/// The end of a watched run in the response.
fn finish(r: &mut Response, pm: Pm, out: RunOutput, w: &Progress, limit: Duration) {
    let timed_out = out.timed_out;
    crate::ops::output(r, out);
    if let Some(line) = &w.locked {
        r.ok = false;
        r.code = Some("locked".into());
        r.message = Some(format!("another package program holds the package system lock: {line}. Try again when it has finished."));
    } else if w.stopped {
        r.ok = false;
        r.code = Some("stopped".into());
        r.message = Some("stopped by the owner before anything was installed".into());
    } else if timed_out {
        r.message = Some(format!("stopped at the time limit of {} minutes; {}", limit.as_secs() / 60, repair_hint(pm)));
    }
}

fn package_manager(sys: &dyn System) -> Result<Pm, Fail> {
    detect(sys).map_or_else(|| fail("unsupported", "no supported package manager (apt, dnf, pacman)"), Ok)
}

pub(crate) fn update(sys: &mut dyn System, dry: bool, r: &mut Response) -> Result<(), Fail> {
    let pm = package_manager(&*sys)?;
    let Some(a) = update_argv(pm) else {
        return fail("unsupported", "on Arch the package lists are refreshed only together with the upgrade (pacman -Syu): use upgrade");
    };
    if dry {
        r.ok = true;
        r.after = Some("would refresh the package lists".into());
        return Ok(());
    }
    exclusive(sys, "package_update", |sys| {
        let mut w = Progress::new(pm, true, true);
        let out = sys.run_lines(&a, UPDATE_LIMIT, &mut w);
        finish(r, pm, out, &w, UPDATE_LIMIT);
        if r.ok {
            r.after = Some("package lists refreshed".into());
        }
        Ok(())
    })
}

pub(crate) fn upgrade(sys: &mut dyn System, security_only: bool, dry: bool, r: &mut Response) -> Result<(), Fail> {
    let pm = package_manager(&*sys)?;
    if pm == Pm::Pacman {
        return fail("unsupported", PACMAN_BY_HAND);
    }
    let (Some(sim_argv), Some(run_argv)) = (simulate_argv(pm, security_only), upgrade_argv(pm, security_only)) else {
        return fail("unsupported", "securityOnly is supported only with dnf (apt-get and pacman have no fixed form for it)");
    };
    let mut sw = Progress::new(pm, false, false);
    let sim = sys.run_lines(&sim_argv, SIMULATE_LIMIT, &mut sw);
    let failed = simulation_failed(pm, &sim) || sw.locked.is_some();
    let sim_text = sim.stdout.clone();
    if dry || failed {
        finish(r, pm, sim, &sw, SIMULATE_LIMIT);
        // dnf's `--assumeno` ends with exit 1 on a fine resolution.
        r.ok = !failed;
        if !failed {
            r.code = None;
        } else if r.code.is_none() {
            r.code = Some("failed".into());
        }
        return Ok(());
    }
    let removed = removals(pm, &sim_text);
    if !removed.is_empty() {
        r.stdout = sim_text;
        return fail("would_remove", format!("the upgrade would remove packages, so nothing was done: {}", removed.join(" ")));
    }
    let names = upgraded_names(pm, &sim_text);
    let held = held_back(pm, &sim_text);
    if nothing_to_upgrade(pm, &sim_text) {
        r.ok = true;
        r.after = Some(if held.is_empty() { "nothing to upgrade".into() } else { format!("nothing to upgrade; held back {}: {}", held.len(), held.join(" ")) });
        return Ok(());
    }
    exclusive(sys, "package_upgrade", |sys| {
        let mut w = Progress::new(pm, false, true);
        let out = sys.run_lines(&run_argv, UPGRADE_LIMIT, &mut w);
        finish(r, pm, out, &w, UPGRADE_LIMIT);
        let mut after = format!("upgraded {}: {}", names.len(), names.join(" "));
        if !held.is_empty() {
            after.push_str(&format!("; held back {}: {}", held.len(), held.join(" ")));
        }
        r.after = Some(if r.ok { after } else { format!("(not finished) planned: {after}") });
        Ok(())
    })
}

/// `package_stop`: ask the running update or upgrade to stop (section 6.6).
pub(crate) fn stop(sys: &mut dyn System, r: &mut Response) -> Result<(), Fail> {
    let Some(op) = busy(&*sys) else { return fail("not_allowed", "no package operation runs") };
    if op != "package_update" && op != "package_upgrade" {
        return fail("not_allowed", format!("{op} cannot be stopped"));
    }
    if let Err(e) = sys.write(Path::new(STOP_FLAG), "stop\n", 0o600) {
        return fail("failed", e.to_string());
    }
    r.ok = true;
    r.after = Some("stop requested: it stops only while nothing is being installed".into());
    Ok(())
}

pub(crate) fn info(sys: &mut dyn System, r: &mut Response) {
    r.ok = true;
    r.info = Some(json!({"api": API, "version": env!("CARGO_PKG_VERSION"), "ops": OPS, "rootShell": sys.exists(Path::new(ROOT_SHELL_FLAG))}));
}
