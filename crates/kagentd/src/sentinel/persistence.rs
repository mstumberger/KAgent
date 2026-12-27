//! Persistence watch (docs/specs/alerts.md section 4): snapshot the places attackers
//! use to come back after a reboot, diff every 10 minutes against a baseline.
//! First run is silent; re-baselining is an explicit owner action.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::scan_gate::{self, Decision};
use crate::watch::{AlertManager, Hit, Severity};

/// item id ("kind:detail") -> content hash ("" when only existence matters).
pub type Snapshot = BTreeMap<String, String>;

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().take(12).map(|x| format!("{x:02x}")).collect()
}

fn files_in(dir: &Path, kind: &str, recursive: bool, snap: &mut Snapshot) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = p.display().to_string();
        // Files KAgent manages itself are not intrusions.
        if name.contains("kagent") {
            continue;
        }
        let meta = std::fs::symlink_metadata(&p);
        if meta.as_ref().is_ok_and(|m| m.is_dir()) {
            if recursive {
                files_in(&p, kind, true, snap);
            }
            continue;
        }
        let hash = std::fs::read(&p).map(|b| sha(&b)).unwrap_or_default();
        snap.insert(format!("{kind}:{name}"), hash);
    }
}

/// `suid_roots`: the folders to walk for setuid programs now (none: the items of the last walk are the caller's to carry over).
pub fn take(home: &Path, suid_roots: &[&str]) -> Snapshot {
    let mut s = Snapshot::new();
    for line in std::fs::read_to_string(home.join(".ssh/authorized_keys")).unwrap_or_default().lines() {
        let l = line.trim();
        if !l.is_empty() && !l.starts_with('#') {
            s.insert(format!("authorized_key:{}", sha(l.as_bytes())), String::new());
        }
    }
    files_in(&home.join(".config/systemd/user"), "user_unit", true, &mut s);
    files_in(Path::new("/etc/systemd/system"), "system_unit", true, &mut s);
    files_in(&home.join(".config/autostart"), "autostart", false, &mut s);
    files_in(Path::new("/etc/xdg/autostart"), "autostart", false, &mut s);
    for d in ["/etc/cron.d", "/etc/cron.daily", "/etc/cron.hourly", "/etc/cron.weekly"] {
        files_in(Path::new(d), "cron", false, &mut s);
    }
    files_in(Path::new("/etc/sudoers.d"), "sudoers", false, &mut s);
    files_in(Path::new("/etc/pam.d"), "pam", false, &mut s);
    if let Ok(out) = kagent_core::footprint::std_command("crontab").arg("-l").output() {
        if out.status.success() && !out.stdout.is_empty() {
            s.insert("crontab:user".into(), sha(&out.stdout));
        }
    }
    s.insert("ld_preload:/etc/ld.so.preload".into(), std::fs::read("/etc/ld.so.preload").map(|b| sha(&b)).unwrap_or_else(|_| "absent".into()));
    for rc in [".bashrc", ".profile", ".bash_profile", ".zshrc", ".config/fish/config.fish"] {
        if let Ok(b) = std::fs::read(home.join(rc)) {
            s.insert(format!("shell_rc:{}", home.join(rc).display()), sha(&b));
        }
    }
    let taint = std::fs::read_to_string("/proc/sys/kernel/tainted").unwrap_or_default().trim().parse::<u64>().unwrap_or(0);
    // Bits 12 (O, out-of-tree) and 13 (E, unsigned) mark foreign kernel code.
    s.insert("taint:foreign_modules".into(), ((taint >> 12) & 0b11).to_string());
    if !suid_roots.is_empty() {
        for l in suid_scan(suid_roots) {
            s.insert(format!("suid:{l}"), String::new());
        }
    }
    s
}

/// The `find` of setuid-root programs under `roots`. It walks millions of entries on one filesystem: a full core for
/// seconds and gigabytes of page cache, so it runs at idle CPU and IO priority (`nice`, `ionice -c 3`); without them it
/// runs as it is. When it runs is `scan_gate`'s decision.
fn suid_scan(roots: &[&str]) -> Vec<String> {
    let find: Vec<&str> = std::iter::once("find").chain(roots.iter().copied()).chain(["-xdev", "-user", "root", "-perm", "-4000", "-type", "f"]).collect();
    kagent_core::footprint::note_spawn("find");
    let gentle = std::process::Command::new("nice").args(["-n", "19", "ionice", "-c", "3"]).args(&find).output();
    let out = match gentle {
        Ok(o) if o.status.success() || !o.stdout.is_empty() => o,
        _ => match std::process::Command::new(find[0]).args(&find[1..]).output() {
            Ok(o) => o,
            Err(_) => return Vec::new(),
        },
    };
    String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect()
}

/// Added or changed items -> hits. Removals are not intrusions (uninstalls).
pub fn diff(base: &Snapshot, now: &Snapshot, suid_scanned: bool) -> Vec<Hit> {
    let mut out = Vec::new();
    for (k, v) in now {
        let (kind, detail) = k.split_once(':').unwrap_or((k, ""));
        if kind == "suid" && !suid_scanned {
            continue;
        }
        let change = match base.get(k) {
            None => "new",
            Some(old) if old != v => "changed",
            _ => continue,
        };
        if kind == "ld_preload" && v == "absent" {
            continue;
        }
        if kind == "taint" && v == "0" {
            continue;
        }
        let (rule, severity, title, proposal) = match kind {
            "authorized_key" => ("persist-authorized-keys", Severity::High, "New SSH key in ~/.ssh/authorized_keys".to_string(), "if you did not add it: remove it, check logins (journal unit=ssh) and rotate keys"),
            "user_unit" | "system_unit" => {
                let content = std::fs::read_to_string(detail).unwrap_or_default();
                let suspicious = content.lines().filter(|l| l.trim_start().starts_with("Exec")).any(|l| l.contains("/tmp/") || l.contains("/dev/shm") || l.contains("/.cache/") || l.contains("/."));
                ("persist-unit", if suspicious { Severity::High } else { Severity::Review }, format!("Systemd unit {change}: {detail}"), "read the unit (read_file); if unknown: systemd stop + disable it and find who created it")
            }
            "autostart" => ("persist-autostart", Severity::Review, format!("Autostart entry {change}: {detail}"), "check the Exec line of the .desktop file"),
            "cron" | "crontab" => ("persist-cron", Severity::Review, format!("Scheduled job {change}: {detail}"), "inspect the cron entry"),
            "suid" => ("persist-suid", Severity::High, format!("New setuid-root program: {detail}"), "check its package owner (OWNER_CMD) and hash; unowned SUID binaries are a classic backdoor"),
            "ld_preload" => ("persist-preload", Severity::High, "/etc/ld.so.preload changed".to_string(), "every program now loads that library: read the file, remove unknown entries"),
            "sudoers" | "pam" => ("sudoers-change", Severity::High, format!("Authentication config {change}: {detail}"), "check who changed sudo/PAM config (package history: what_changed, journal)"),
            "shell_rc" => ("persist-shell-rc", Severity::Info, format!("Shell startup file {change}: {detail}"), "if you did not edit it, look for curl/wget/nc or base64 lines"),
            "taint" => ("module-foreign", Severity::Review, "Out-of-tree or unsigned kernel module loaded".to_string(), "kernel_info section=modules / taint: NVIDIA or VirtualBox explain this; anything else, investigate"),
            _ => continue,
        };
        out.push(Hit {
            rule,
            key: format!("{rule}:{k}"),
            severity,
            title,
            cause: format!("{kind} {change} since the baseline"),
            evidence: k.clone(),
            proposal: proposal.replace("OWNER_CMD", kagent_core::platform::package_manager().owner_cmd()),
            threshold: None,
            cooldown: Duration::from_secs(24 * 3600),
        });
    }
    out
}

pub fn baseline_path(data: &Path) -> PathBuf {
    data.join("sentinel/baseline.json")
}

pub fn rebaseline(data: &Path, home: &Path) -> anyhow::Result<usize> {
    let all = Decision { usr: true, home: true };
    let snap = take(home, &all.roots());
    let mut state = scan_gate::State::load(&state_path(data));
    state.record(all, &scan_gate::read_inputs(), chrono::Utc::now().timestamp());
    state.save(&state_path(data));
    std::fs::create_dir_all(baseline_path(data).parent().unwrap())?;
    std::fs::write(baseline_path(data), serde_json::to_vec_pretty(&snap)?)?;
    Ok(snap.len())
}

pub fn state_path(data: &Path) -> PathBuf {
    data.join("sentinel/scan-state.json")
}

/// The baseline's setuid items of the walks that did not run now, added to a snapshot: the diff then reports only what a walk saw.
pub fn carry_over(now: &mut Snapshot, base: &Snapshot, walked: Decision) {
    for (k, v) in base {
        let Some(path) = k.strip_prefix("suid:") else { continue };
        let walked_here = if scan_gate::is_home_item(path) { walked.home } else { walked.usr };
        if !walked_here {
            now.insert(k.clone(), v.clone());
        }
    }
}

/// The walks wait for mains (footprint.md section 7.3); the first baseline does not (a baseline must exist, or every setuid program would read as new).
pub(crate) fn gate(d: Decision, has_baseline: bool) -> Decision {
    if d.any() && has_baseline && !kagent_core::power::allow(kagent_core::power::Consumer::Scan) { Decision::default() } else { d }
}

pub async fn watch(data: PathBuf, home: PathBuf, alerts: Arc<AlertManager>, cancel: CancellationToken) -> anyhow::Result<()> {
    let first_scan = crate::startup_order::delay("first-scan");
    loop {
        let base: Option<Snapshot> = std::fs::read(baseline_path(&data)).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let mut state = scan_gate::State::load(&state_path(&data));
        let inputs = scan_gate::read_inputs();
        let now_secs = chrono::Utc::now().timestamp();
        // No walk of the file system before the first-scan delay; a first baseline waits for it (it must hold the setuid programs).
        let early = crate::startup_order::since_start() < first_scan;
        let decision = if early { Decision::default() } else { gate(state.decide(&inputs, now_secs, base.is_some()), base.is_some()) };
        if early && base.is_none() {
            tokio::select! { _ = tokio::time::sleep(first_scan.saturating_sub(crate::startup_order::since_start())) => {}, _ = cancel.cancelled() => return Ok(()) }
            continue;
        }
        let (h, roots) = (home.clone(), decision.roots());
        let mut now = tokio::task::spawn_blocking(move || take(&h, &roots)).await?;
        match base {
            None => {
                std::fs::create_dir_all(baseline_path(&data).parent().unwrap())?;
                std::fs::write(baseline_path(&data), serde_json::to_vec_pretty(&now)?)?;
                tracing::info!("persistence baseline taken ({} items)", now.len());
            }
            Some(base) => {
                carry_over(&mut now, &base, decision);
                for hit in diff(&base, &now, true) {
                    // The same difference is found on every pass until the owner takes a new baseline: only another content is news.
                    let content = now.get(hit.evidence.as_str()).cloned().unwrap_or_default();
                    alerts.hit_standing(hit, &content);
                }
            }
        }
        if decision.any() {
            state.record(decision, &inputs, now_secs);
            state.save(&state_path(&data));
        }
        tokio::select! { _ = tokio::time::sleep(Duration::from_secs(600)) => {}, _ = cancel.cancelled() => return Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_rules() {
        let mut base = Snapshot::new();
        base.insert("ld_preload:/etc/ld.so.preload".into(), "absent".into());
        base.insert("shell_rc:/h/.bashrc".into(), "aaa".into());
        base.insert("suid:/usr/bin/sudo".into(), String::new());
        let mut now = base.clone();
        now.insert("authorized_key:abc".into(), String::new());
        now.insert("suid:/usr/local/bin/x".into(), String::new());
        now.insert("shell_rc:/h/.bashrc".into(), "bbb".into());
        now.insert("ld_preload:/etc/ld.so.preload".into(), "1234".into());
        now.remove("suid:/usr/bin/sudo"); // removals are ignored
        let hits = diff(&base, &now, true);
        let rules: Vec<(&str, Severity)> = hits.iter().map(|h| (h.rule, h.severity)).collect();
        assert!(rules.contains(&("persist-authorized-keys", Severity::High)));
        assert!(rules.contains(&("persist-suid", Severity::High)));
        assert!(rules.contains(&("persist-preload", Severity::High)));
        assert!(rules.contains(&("persist-shell-rc", Severity::Info)));
        assert_eq!(hits.len(), 4);
        // SUID items are ignored on rounds without a SUID scan.
        assert_eq!(diff(&base, &now, false).len(), 3);
    }

    #[test]
    fn items_of_a_walk_that_did_not_run_are_carried_over_from_the_baseline() {
        let mut base = Snapshot::new();
        base.insert("suid:/usr/bin/sudo".into(), String::new());
        base.insert("suid:/home/me/odd".into(), String::new());
        base.insert("shell_rc:/h/.bashrc".into(), "a".into());
        // Only /usr was walked: it found sudo and a new program; /home keeps the baseline's item.
        let mut now = Snapshot::new();
        now.insert("suid:/usr/bin/sudo".into(), String::new());
        now.insert("suid:/usr/bin/new".into(), String::new());
        carry_over(&mut now, &base, Decision { usr: true, home: false });
        assert!(now.contains_key("suid:/home/me/odd") && !now.contains_key("shell_rc:/h/.bashrc"));
        let hits = diff(&base, &now, true);
        assert_eq!(hits.len(), 1, "{:?}", hits.iter().map(|h| &h.key).collect::<Vec<_>>());
        assert!(hits[0].title.contains("/usr/bin/new"));
        // No walk at all: nothing new, nothing lost.
        let mut none = Snapshot::new();
        carry_over(&mut none, &base, Decision::default());
        assert_eq!(none.len(), 2);
        assert!(diff(&base, &none, true).is_empty());
    }

    #[test]
    fn snapshot_of_a_fake_home() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ssh")).unwrap();
        std::fs::write(home.path().join(".ssh/authorized_keys"), "ssh-ed25519 AAAA me\n# comment\n").unwrap();
        std::fs::create_dir_all(home.path().join(".config/systemd/user")).unwrap();
        std::fs::write(home.path().join(".config/systemd/user/x.service"), "[Service]\nExecStart=/tmp/x\n").unwrap();
        std::fs::write(home.path().join(".config/systemd/user/kagent-heartbeat.timer"), "x").unwrap();
        let s = take(home.path(), &[]);
        assert_eq!(s.keys().filter(|k| k.starts_with("authorized_key:")).count(), 1);
        assert!(s.keys().any(|k| k.ends_with("x.service")));
        assert!(!s.keys().any(|k| k.contains("kagent")), "own files ignored");
        let hits = diff(&Snapshot::new(), &s, false);
        let unit = hits.iter().find(|h| h.rule == "persist-unit" && h.title.ends_with("x.service")).unwrap();
        assert_eq!(unit.severity, Severity::High, "ExecStart in /tmp is suspicious");
    }
}
