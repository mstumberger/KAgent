//! Watcher tasks: a journal stream plus periodic checks. Each runs supervised: a crash
//! restarts it with backoff and after repeated failures raises an info alert.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::path::Path;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

use super::cadence::Cadence;
use super::rules::{self, Entry, Hit, Severity};
use super::{hwmon, units};
use super::AlertManager;
use crate::seccheck::host_pass::{self, ThisPc};

async fn sh(argv: &[&str]) -> Option<String> {
    let out = kagent_core::footprint::tokio_command(argv[0]).args(&argv[1..]).env("LC_ALL", "C.UTF-8").output().await.ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn supervise<F, Fut>(name: &'static str, alerts: Arc<AlertManager>, cancel: CancellationToken, f: F)
where
    F: Fn(Arc<AlertManager>, CancellationToken) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
{
    tokio::spawn(async move {
        let mut failures = 0u32;
        while !cancel.is_cancelled() {
            match f(alerts.clone(), cancel.clone()).await {
                Ok(()) => break,
                Err(e) => {
                    failures += 1;
                    tracing::warn!(watcher = name, "watcher failed ({failures}): {e:#}");
                    if failures == 3 {
                        alerts.hit(Hit {
                            rule: "watcher-failed",
                            key: format!("watcher:{name}"),
                            severity: Severity::Info,
                            title: format!("Watcher {name} keeps failing"),
                            cause: format!("{e:#}"),
                            evidence: String::new(),
                            proposal: "check kagentd logs".into(),
                            threshold: None,
                            cooldown: Duration::from_secs(24 * 3600),
                        });
                    }
                    let backoff = [5, 30, 300][(failures as usize - 1).min(2)];
                    tokio::select! { _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}, _ = cancel.cancelled() => break }
                }
            }
        }
    });
}

async fn journal(alerts: Arc<AlertManager>, cancel: CancellationToken) -> anyhow::Result<()> {
    let mut child = kagent_core::footprint::tokio_command("journalctl")
        .args(["-f", "-o", "json", "--since", "now", "--no-pager"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    loop {
        tokio::select! {
            l = lines.next_line() => {
                let Some(l) = l? else { anyhow::bail!("journalctl ended") };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&l) else { continue };
                if let Some(e) = Entry::from_json(&v) {
                    let quiet = alerts.quiet_now();
                    for h in rules::journal_rules(&e, quiet) {
                        alerts.hit(h);
                    }
                }
            }
            _ = cancel.cancelled() => return Ok(()),
        }
    }
}

async fn periodic(alerts: Arc<AlertManager>, cancel: CancellationToken, priv_ok: bool, data_dir: std::path::PathBuf, this_pc: Arc<ThisPc>) -> anyhow::Result<()> {
    let mut hot: HashMap<String, u32> = HashMap::new();
    let mut seen_failed: HashSet<String> = HashSet::new();
    let mut units = units::FailedUnits::default();
    let mut first_units = true;
    startup_checks(&alerts, &data_dir).await;
    let t0 = Instant::now();
    // Temperatures every round; the GPU every 2 minutes and only while the card is awake (nvidia-smi would wake it); failed units
    // every minute (a D-Bus call, no program); disks every 5 minutes; updates daily. The round is 30 s, 4x that while idle.
    let (mut gpu, mut failed, mut disks, mut daily) = (
        Cadence::new(Duration::from_secs(120), t0 + Duration::from_secs(60)),
        Cadence::new(Duration::from_secs(60), t0),
        Cadence::new(Duration::from_secs(300), t0 + Duration::from_secs(150)),
        Cadence::new(Duration::from_secs(24 * 3600), t0 + Duration::from_secs(150)),
    );
    // The signs on this PC (security-checks.md section 19.7): the first look waits one full period, and reads nothing while switched off.
    let mut signs = host_pass::cadence(t0);
    loop {
        let now = Instant::now();
        for (label, t, high) in hwmon::read(Path::new("/sys/class/hwmon")) {
            let c = hot.entry(label.clone()).or_default();
            *c = if t >= high { *c + 1 } else { 0 };
            if *c == 4 {
                alerts.hit(rules::thermal_hit(&label, t, high));
            }
        }
        if gpu.due(now) && hwmon::nvidia_awake(Path::new("/sys/bus/pci/devices")) == Some(true) {
            if let Some(g) = sh(&["nvidia-smi", "--query-gpu=temperature.gpu", "--format=csv,noheader,nounits"]).await {
                if let Ok(t) = g.trim().parse::<f64>() {
                    // Every 2 minutes now (it was every 30 s): two readings in a row, a sustained heat of 2 to 4 minutes (it was 2).
                    let c = hot.entry("gpu".into()).or_default();
                    *c = if t >= 85.0 { *c + 1 } else { 0 };
                    if *c == 2 {
                        alerts.hit(rules::thermal_hit("NVIDIA GPU", t, 85.0));
                    }
                }
            }
        }
        if failed.due(now) {
            for user in [false, true] {
                let names = match units.list(user).await {
                    Some(n) => n,
                    None => rules::failed_units(&sh(if user { &["systemctl", "--user", "--failed", "--output=json"][..] } else { &["systemctl", "--failed", "--output=json"][..] }).await.unwrap_or_default()),
                };
                failed_alerts(&alerts, &mut seen_failed, &names, user, first_units);
            }
            first_units = false;
        }
        if disks.due(now) {
            let df = sh(&kagent_core::health::disk::DF_ARGV).await.unwrap_or_default();
            for (mount, pct) in kagent_core::health::disk::usage_rows(&kagent_core::health::disk::parse_df(&df)) {
                if let Some(h) = rules::disk_hit(&mount, pct) {
                    alerts.hit_standing(h, "");
                }
            }
        }
        if signs.due(now) {
            // Files are read, so not on the threads that serve.
            let look = this_pc.clone();
            tokio::task::spawn_blocking(move || look.pass()).await?;
        }
        if daily.due(now) {
            daily_checks(&alerts, priv_ok).await;
        }
        tokio::select! { _ = tokio::time::sleep(periodic_wait()) => {}, _ = cancel.cancelled() => return Ok(()) }
    }
}

/// The alerts for the failed units of one bus: one per template and count, once.
fn failed_alerts(alerts: &AlertManager, seen: &mut HashSet<String>, failed: &[String], user: bool, first: bool) {
    for (template, n, example) in rules::group_failed(failed) {
        let key = format!("{}:{template}:{n}", if user { "user" } else { "system" });
        if !seen.insert(key) {
            continue;
        }
        // Units already failed when KAgent starts are old news: informational.
        let severity = if first { Severity::Info } else { Severity::Review };
        let what = if n > 1 { format!("{n} failed instances of {template}") } else { format!("Service failed: {template}") };
        alerts.hit(Hit {
            rule: "unit-failed",
            key: format!("unit:{}:{template}", if user { "user" } else { "system" }),
            severity,
            title: format!("{what}{}", if user { " (user)" } else { "" }),
            cause: if template.contains("drkonqi") || template.contains("whoopsie") {
                "crash reporter runs: applications crashed (see crashes)".into()
            } else {
                "a systemd unit is in the failed state".into()
            },
            evidence: example.clone(),
            proposal: {
                let scope = if user { " --user" } else { "" };
                if n > 1 {
                    format!("see `systemctl{scope} --failed`; inspect one with `systemctl{scope} status '{template}@*'`; `systemctl{scope} reset-failed` clears them")
                } else {
                    format!("`systemctl{scope} status {template}` and `journalctl{scope} -u {template} -n 50`")
                }
            },
            threshold: None,
            cooldown: Duration::from_secs(6 * 3600),
        });
    }
}

async fn startup_checks(alerts: &AlertManager, data_dir: &std::path::Path) {
    // NVIDIA card present but module not loaded (typical after a kernel update when the
    // DKMS build failed). Also remember the kernel to spot updates. Read from /proc and /sys: no `uname`, no `lspci`.
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string();
    let marker = data_dir.join("last-kernel");
    let previous = std::fs::read_to_string(&marker).unwrap_or_default();
    let _ = std::fs::write(&marker, &kernel);
    let nvidia = hwmon::nvidia_devices(Path::new("/sys/bus/pci/devices"));
    if !nvidia.is_empty() && !std::path::Path::new("/sys/module/nvidia").exists() {
        alerts.hit(Hit {
            rule: "dkms-broken",
            key: format!("dkms:{kernel}"),
            severity: Severity::High,
            title: format!("NVIDIA driver not loaded on kernel {kernel}"),
            cause: if previous.trim() != kernel && !previous.is_empty() { format!("kernel changed from {} - the driver module probably did not build", previous.trim()) } else { "the nvidia module is not loaded".into() },
            evidence: nvidia.join("\n"),
            proposal: "run the after-kernel-update playbook (drivers tool, dkms status)".into(),
            threshold: None,
            cooldown: Duration::from_secs(24 * 3600),
        });
    }
}

async fn daily_checks(alerts: &AlertManager, priv_ok: bool) {
    let ctx = kagent_core::tool::ToolContext::standalone(Duration::from_secs(120), 512_000);
    let up = kagent_core::platform::packages::updates(&ctx, kagent_core::platform::package_manager()).await;
    let sec: Vec<String> = up.security.unwrap_or_default();
    if !sec.is_empty() {
        alerts.hit(Hit {
            rule: "security-updates",
            key: "secupd".into(),
            severity: Severity::Info,
            title: format!("{} security updates waiting", sec.len()),
            cause: "packages with security fixes are not installed yet".into(),
            evidence: sec.iter().take(15).cloned().collect::<Vec<_>>().join("\n"),
            proposal: "install them (package install, or the Software app)".into(),
            threshold: None,
            cooldown: Duration::from_secs(24 * 3600),
        });
    }
    let _ = priv_ok; // SMART needs a root call per disk: done by the agent on demand (disk_health).
}

pub fn start(alerts: Arc<AlertManager>, cancel: CancellationToken, priv_ok: bool, data_dir: std::path::PathBuf, this_pc: Arc<ThisPc>) {
    supervise("journal", alerts.clone(), cancel.clone(), journal);
    // The periodic checks read the machine: they start after the desktop has settled (startup_order.rs).
    supervise("periodic", alerts, cancel, move |a, c| {
        let (data_dir, this_pc) = (data_dir.clone(), this_pc.clone());
        async move {
            tokio::select! { _ = tokio::time::sleep(crate::startup_order::delay("periodic")) => {}, _ = c.cancelled() => return Ok(()) }
            periodic(a, c, priv_ok, data_dir, this_pc).await
        }
    });
}

/// The wait between two passes of the periodic checks: 30 s, stretched while idle and on battery (footprint.md sections 4 and 7.3).
pub fn periodic_wait() -> Duration {
    kagent_core::power::pace_idle(kagent_core::power::Consumer::Periodic, Duration::from_secs(30))
}
