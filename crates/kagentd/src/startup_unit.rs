//! The daemon's systemd unit: its text, the limits of docs/specs/footprint.md section 4, what an installed unit lacks, and the owner's
//! click that adds it. Split from `startup.rs`.

use std::path::Path;

use serde::Serialize;

use crate::startup::{run, unit_path};

/// The limits of the daemon's unit (docs/specs/footprint.md section 4): generous against the 40 to 80 MB a run needs, so that a
/// build the agent starts through `exec` is not the casualty; the coding agents and the window run in scopes of their own.
pub const LIMITS: [&str; 4] = ["MemoryHigh=1G", "MemoryMax=4G", "CPUWeight=80", "TasksMax=4096"];

/// The text of a new unit, with the limits.
pub fn unit_text(workdir: &Path, exe: &Path) -> String {
    format!(
        "# Managed by kagentd (settings.startup.autostart). The ExecStart and WorkingDirectory lines follow the binary; the rest is yours.\n\
[Unit]\n\
Description=KAgent system agent daemon\n\
After=graphical-session.target pipewire.service\n\
PartOf=graphical-session.target\n\
\n\
[Service]\n\
WorkingDirectory={}\n\
ExecStart={} serve\n\
Restart=on-failure\n\
RestartSec=3\n\
{}\
\n\
[Install]\n\
WantedBy=graphical-session.target\n",
        workdir.display(),
        exe.display(),
        LIMITS.iter().map(|l| format!("{l}\n")).collect::<String>()
    )
}

/// An installed unit with `WorkingDirectory=` and `ExecStart=` pointing at this binary; every other line as it is.
pub fn follow_binary(unit: &str, workdir: &Path, exe: &Path) -> String {
    let mut out: Vec<String> = unit
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("WorkingDirectory=") {
                format!("WorkingDirectory={}", workdir.display())
            } else if l.trim_start().starts_with("ExecStart=") {
                format!("ExecStart={} serve", exe.display())
            } else {
                l.to_string()
            }
        })
        .collect();
    if unit.ends_with('\n') {
        out.push(String::new());
    }
    out.join("\n")
}

fn limit_key(line: &str) -> &str {
    line.split('=').next().unwrap_or(line)
}

/// The limits the unit text does not set yet (a key that is set, to any value, is the owner's).
pub fn missing_limits(unit: &str) -> Vec<&'static str> {
    LIMITS.iter().copied().filter(|l| !unit.lines().any(|u| limit_key(u.trim()) == limit_key(l))).collect()
}

/// The unit with `add` at the end of its `[Service]` section.
pub fn with_limits(unit: &str, add: &[&str]) -> String {
    let lines: Vec<&str> = unit.lines().collect();
    let Some(start) = lines.iter().position(|l| l.trim() == "[Service]") else { return unit.to_string() };
    let end = lines[start + 1..].iter().position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |i| start + 1 + i);
    let last = (start..end).rev().find(|&i| !lines[i].trim().is_empty()).unwrap_or(start);
    let mut out: Vec<String> = lines[..=last].iter().map(|l| l.to_string()).collect();
    out.extend(add.iter().map(|l| l.to_string()));
    out.extend(lines[last + 1..].iter().map(|l| l.to_string()));
    out.join("\n") + "\n"
}

/// What the page says about the installed unit.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnitStatus {
    pub installed: bool,
    pub path: String,
    /// The lines that "Update the unit" would add.
    pub would_add: Vec<String>,
    pub can_update: bool,
    pub note: String,
}

pub fn unit_status_at(path: &Path, home_set: bool) -> UnitStatus {
    let text = std::fs::read_to_string(path).ok();
    let would_add: Vec<String> = text.as_deref().map(missing_limits).unwrap_or_default().iter().map(|s| s.to_string()).collect();
    let can_update = text.is_some() && !would_add.is_empty() && !home_set;
    let note = match (&text, would_add.is_empty(), home_set) {
        (None, _, _) => "no unit is installed: autostart is off or the unit lives elsewhere".to_string(),
        (_, _, true) => "this daemon runs under KAGENT_HOME and leaves the unit alone".to_string(),
        (Some(_), true, _) => "the unit has the limits".to_string(),
        _ => "the unit can be updated: the limits apply at the next start of the daemon".to_string(),
    };
    UnitStatus { installed: text.is_some(), path: path.display().to_string(), would_add, can_update, note }
}

pub fn unit_status() -> UnitStatus {
    unit_status_at(&unit_path(), std::env::var_os("KAGENT_HOME").is_some())
}

/// The owner's click: add the missing limits to the unit at `path`; returns the lines added.
pub fn update_unit_at(path: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let add = missing_limits(&text);
    if add.is_empty() {
        return Ok(vec![]);
    }
    let new = with_limits(&text, &add);
    if !new.contains("[Service]") {
        return Err("the unit has no [Service] section".into());
    }
    std::fs::write(path, new).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(add.iter().map(|s| s.to_string()).collect())
}

pub fn update_unit() -> Result<Vec<String>, String> {
    if std::env::var_os("KAGENT_HOME").is_some() {
        return Err("this daemon runs under KAGENT_HOME: it does not change the owner's unit".into());
    }
    let added = update_unit_at(&unit_path())?;
    if !added.is_empty() {
        run(&["systemctl", "--user", "daemon-reload"]);
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD_UNIT: &str = "# Managed by kagentd (settings.startup.autostart). Manual edits are overwritten.\n[Unit]\nDescription=KAgent system agent daemon\nAfter=graphical-session.target pipewire.service\nPartOf=graphical-session.target\n\n[Service]\nWorkingDirectory=/old/dir\nExecStart=/old/bin/kagentd serve\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy=graphical-session.target\n";

    #[test]
    fn a_new_unit_has_the_limits_and_an_old_one_lacks_them() {
        let new = unit_text(Path::new("/w"), Path::new("/w/bin/kagentd"));
        assert!(missing_limits(&new).is_empty(), "{new}");
        for l in LIMITS {
            assert!(new.contains(l));
        }
        assert_eq!(missing_limits(OLD_UNIT), LIMITS, "an old unit has none of them");
        assert_eq!(missing_limits("[Service]\nMemoryHigh=200M\n"), ["MemoryMax=4G", "CPUWeight=80", "TasksMax=4096"], "a key the owner set is the owner's");
    }

    #[test]
    fn the_start_moves_only_the_binary_lines_of_an_installed_unit() {
        let moved = follow_binary(OLD_UNIT, Path::new("/new"), Path::new("/new/bin/kagentd"));
        assert!(moved.contains("WorkingDirectory=/new\n") && moved.contains("ExecStart=/new/bin/kagentd serve\n"));
        assert!(missing_limits(&moved).len() == LIMITS.len(), "the limits are not added silently");
        assert_eq!(moved.replace("/new/bin/kagentd", "/old/bin/kagentd").replace("WorkingDirectory=/new", "WorkingDirectory=/old/dir"), OLD_UNIT, "every other line as it was");
        let same = follow_binary(OLD_UNIT, Path::new("/old/dir"), Path::new("/old/bin/kagentd"));
        assert_eq!(same, OLD_UNIT, "the same binary: byte for byte, so nothing is written");
    }

    #[test]
    fn the_page_says_what_would_change_and_the_click_writes_into_the_service_section() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("kagentd.service");
        assert!(!unit_status_at(&p, false).installed);
        std::fs::write(&p, OLD_UNIT).unwrap();
        let st = unit_status_at(&p, false);
        assert!(st.installed && st.can_update && st.would_add == LIMITS && st.note.contains("can be updated"), "{st:?}");
        assert!(!unit_status_at(&p, true).can_update, "never from a KAGENT_HOME instance");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), OLD_UNIT, "looking changes nothing");
        let added = update_unit_at(&p).unwrap();
        assert_eq!(added, LIMITS);
        let text = std::fs::read_to_string(&p).unwrap();
        let service = text.split("[Service]").nth(1).unwrap().split("[Install]").next().unwrap();
        assert!(LIMITS.iter().all(|l| service.contains(l)), "the limits are in [Service]: {text}");
        assert!(text.contains("RestartSec=3\nMemoryHigh=1G\n") && text.contains("TasksMax=4096\n\n[Install]"), "{text}");
        assert!(update_unit_at(&p).unwrap().is_empty(), "idempotent");
        assert!(unit_status_at(&p, false).would_add.is_empty());
    }
}
