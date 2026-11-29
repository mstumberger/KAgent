//! Pure parsers of the health collectors, tested on recorded samples (`samples.rs`).

use std::path::PathBuf;

use serde_json::Value;

use super::model::*;

/// `1.2G`, `512M`, `4.0K`, `1.2GB`, `12.29kB`, `3 MiB`, `0B`: bytes. Binary units for the
/// short and `iB` forms (journalctl), decimal for `kB`/`MB`/`GB` (docker).
pub fn parse_size(text: &str) -> Option<u64> {
    let t = text.trim();
    let split = t.find(|c: char| !(c.is_ascii_digit() || c == '.'))?.min(t.len());
    let (num, unit) = t.split_at(split);
    let n: f64 = num.parse().ok()?;
    let unit = unit.trim();
    let mult: f64 = match unit {
        "B" | "" => 1.0,
        "K" | "KiB" => 1024.0,
        "M" | "MiB" => 1024.0 * 1024.0,
        "G" | "GiB" => 1024.0f64.powi(3),
        "T" | "TiB" => 1024.0f64.powi(4),
        "kB" | "KB" => 1000.0,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    Some((n * mult) as u64)
}

pub fn signal_name(sig: i32) -> &'static str {
    match sig {
        3 => "QUIT",
        4 => "ILL",
        5 => "TRAP",
        6 => "ABRT",
        7 => "BUS",
        8 => "FPE",
        9 => "KILL",
        11 => "SEGV",
        15 => "TERM",
        31 => "SYS",
        _ => "signal",
    }
}

/// `coredumpctl list --json=short`.
pub fn parse_coredumps(json: &str) -> Result<Vec<CoreEntry>, String> {
    let v: Value = serde_json::from_str(json.trim()).map_err(|e| format!("not JSON: {e}"))?;
    let rows = v.as_array().ok_or("not a list")?;
    let mut out = Vec::new();
    for r in rows {
        let Some(time) = r.get("time").and_then(Value::as_i64) else { continue };
        out.push(CoreEntry {
            time: time / 1_000_000,
            pid: r.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32,
            uid: r.get("uid").and_then(Value::as_u64).unwrap_or(0) as u32,
            sig: r.get("sig").and_then(Value::as_i64).unwrap_or(0) as i32,
            corefile: r.get("corefile").and_then(Value::as_str).unwrap_or("").to_string(),
            exe: r.get("exe").and_then(Value::as_str).unwrap_or("").to_string(),
            size: r.get("size").and_then(Value::as_u64).unwrap_or(0),
        });
    }
    Ok(out)
}

/// `systemctl --failed --no-legend --plain`: `[●] UNIT LOAD ACTIVE SUB DESCRIPTION`.
pub fn parse_failed_units(out: &str) -> Vec<FailedUnit> {
    out.lines()
        .filter_map(|l| {
            let l = l.trim().trim_start_matches(['●', '*']).trim();
            let mut it = l.split_whitespace();
            let name = it.next()?;
            if !name.contains('.') {
                return None;
            }
            let _load = it.next()?;
            let active = it.next()?;
            let _sub = it.next()?;
            if active != "failed" {
                return None;
            }
            Some(FailedUnit { name: name.to_string(), description: it.collect::<Vec<_>>().join(" "), since: String::new() })
        })
        .collect()
}

/// `systemctl show -p StateChangeTimestamp --value UNIT`.
pub fn parse_state_change(out: &str) -> String {
    out.lines().next().unwrap_or("").trim().to_string()
}

/// `journalctl --disk-usage`: `Archived and active journals take up 1.2G in the file system.`
pub fn parse_journal_usage(out: &str) -> Option<u64> {
    let after = out.split("take up").nth(1).or_else(|| out.split("takes up").nth(1))?;
    parse_size(after.split_whitespace().next()?)
}

/// `docker system df --format '{{json .}}'` (one object per line) or `podman system df --format
/// json` (a list). The reclaimable text is `1.2GB (45%)`.
pub fn parse_container_df(tool: &str, out: &str) -> Result<Vec<ContainerUsage>, String> {
    let t = out.trim();
    let rows: Vec<Value> = if t.starts_with('[') {
        serde_json::from_str(t).map_err(|e| format!("not JSON: {e}"))?
    } else {
        t.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).map_err(|e| format!("not JSON: {e}"))).collect::<Result<_, _>>()?
    };
    let get = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).and_then(|s| parse_size(s.split_whitespace().next().unwrap_or(""))).unwrap_or(0);
    Ok(rows
        .iter()
        .filter_map(|r| {
            let kind = r.get("Type").and_then(Value::as_str)?.to_string();
            Some(ContainerUsage { tool: tool.to_string(), kind, size: get(r, "Size"), reclaimable: get(r, "Reclaimable") })
        })
        .collect())
}

/// `/proc/meminfo` plus the RAM-backed total (`Shmem`).
pub fn parse_meminfo(text: &str) -> MemInfo {
    let get = |k: &str| text.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    MemInfo { total_kb: get("MemTotal:"), available_kb: get("MemAvailable:"), swap_total_kb: get("SwapTotal:"), swap_free_kb: get("SwapFree:"), ram_backed_kb: get("Shmem:") }
}

/// `/proc/<pid>/status`: name and `VmRSS`.
pub fn parse_status_rss(pid: u32, text: &str) -> Option<ProcMem> {
    let name = text.lines().find_map(|l| l.strip_prefix("Name:"))?.trim().to_string();
    let rss = text.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.split_whitespace().next()?.parse().ok()?;
    Some(ProcMem { pid, name, rss_kb: rss })
}

/// The file paths of `/proc/<pid>/maps` (the last column when it starts with `/`; ` (deleted)` is dropped).
pub fn parse_maps_paths(text: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for l in text.lines() {
        // Addresses, permissions, offset, device and inode hold no `/`: the path starts at the first one.
        let Some(i) = l.find('/') else { continue };
        let p = PathBuf::from(l[i..].trim().trim_end_matches(" (deleted)"));
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

/// The program name of a crash report file: apport names them `_usr_bin_foo.1000.crash`.
pub fn parse_crash_name(file_name: &str) -> String {
    let stem = file_name.strip_suffix(".crash").unwrap_or(file_name);
    let stem = stem.rsplit_once('.').filter(|(_, uid)| uid.chars().all(|c| c.is_ascii_digit())).map(|(a, _)| a).unwrap_or(stem);
    stem.rsplit('_').next().unwrap_or(stem).to_string()
}

/// Seconds since the epoch of `uptime`'s boot: from `/proc/uptime` text and `now`.
pub fn parse_boot_time(uptime: &str, now: i64) -> Option<i64> {
    let up: f64 = uptime.split_whitespace().next()?.parse().ok()?;
    Some(now - up as i64)
}

/// `1.5 GB`, `112 MB`: decimal units, one decimal for GB and above.
pub fn human(bytes: u64) -> String {
    const U: &[(&str, f64)] = &[("TB", 1e12), ("GB", 1e9), ("MB", 1e6), ("kB", 1e3)];
    for (name, size) in U {
        if bytes as f64 >= *size {
            let v = bytes as f64 / size;
            return if *name == "MB" || *name == "kB" { format!("{v:.0} {name}") } else { format!("{v:.1} {name}") };
        }
    }
    format!("{bytes} B")
}

/// The mount points of `/proc/self/mounts` that are RAM: `tmpfs` and `ramfs`.
pub fn parse_ram_mounts(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let (_dev, point, fstype) = (it.next()?, it.next()?, it.next()?);
            matches!(fstype, "tmpfs" | "ramfs").then(|| PathBuf::from(point.replace("\\040", " ")))
        })
        .collect()
}
