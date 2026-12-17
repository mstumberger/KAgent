//! The daemon's own cost from `/proc` and the cgroup files: no helper program, pure parsers on recorded samples.

use std::path::Path;

use serde::Serialize;

/// Clock ticks per second of `/proc/<pid>/stat` times. It is 100 on every Linux build this runs on (`getconf CLK_TCK`);
/// std has no `sysconf` and the project takes no libc dependency for it.
pub const CLK_TCK: f64 = 100.0;

/// One reading of a process.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    /// User + system CPU time of the process itself, seconds.
    pub cpu_secs: f64,
    /// CPU time of the children it has waited for (the helper programs), seconds.
    pub children_cpu_secs: f64,
    pub rss_kb: u64,
    pub threads: u64,
    pub open_files: u64,
    /// Seconds since the process started.
    pub uptime_secs: f64,
}

/// `/proc/<pid>/stat`: (utime, stime, cutime, cstime, threads, starttime ticks). The name field may hold spaces and
/// parentheses, so the fields are counted from the last `)`.
pub fn parse_stat(text: &str) -> Option<(f64, f64, f64, f64, u64, f64)> {
    let rest = text.get(text.rfind(')')? + 2..)?;
    let f: Vec<&str> = rest.split_whitespace().collect();
    // After the name: state is field 3, so utime (14) is index 11.
    let n = |i: usize| f.get(i)?.parse::<f64>().ok();
    Some((n(11)? / CLK_TCK, n(12)? / CLK_TCK, n(13)? / CLK_TCK, n(14)? / CLK_TCK, n(17)? as u64, n(19)? / CLK_TCK))
}

/// `VmRSS` of `/proc/<pid>/status` in kB.
pub fn parse_rss_kb(status: &str) -> Option<u64> {
    status.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.split_whitespace().next()?.parse().ok())
}

/// `/proc/uptime` first field.
pub fn parse_uptime(text: &str) -> Option<f64> {
    text.split_whitespace().next()?.parse().ok()
}

/// A process of this machine (`/proc/<pid>` is `proc_root/<pid>`).
pub fn sample_at(proc_root: &Path, pid: &str) -> Option<Sample> {
    let dir = proc_root.join(pid);
    let (utime, stime, cutime, cstime, threads, start) = parse_stat(&std::fs::read_to_string(dir.join("stat")).ok()?)?;
    let up = std::fs::read_to_string(proc_root.join("uptime")).ok().and_then(|t| parse_uptime(&t)).unwrap_or(start);
    Some(Sample {
        cpu_secs: utime + stime,
        children_cpu_secs: cutime + cstime,
        rss_kb: std::fs::read_to_string(dir.join("status")).ok().and_then(|s| parse_rss_kb(&s)).unwrap_or(0),
        threads,
        open_files: std::fs::read_dir(dir.join("fd")).map(|d| d.count() as u64).unwrap_or(0),
        uptime_secs: (up - start).max(0.0),
    })
}

pub fn sample_self() -> Option<Sample> {
    sample_at(Path::new("/proc"), "self")
}

/// A cgroup (the window's scope): memory, CPU time and processes.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cgroup {
    pub memory_bytes: u64,
    pub cpu_secs: f64,
    pub processes: u64,
}

/// `cpu.stat`: `usage_usec` in seconds.
pub fn parse_cpu_stat(text: &str) -> Option<f64> {
    text.lines().find_map(|l| l.strip_prefix("usage_usec "))?.trim().parse::<f64>().ok().map(|u| u / 1e6)
}

/// The cgroup path of a process: the `0::` line of `/proc/<pid>/cgroup`.
pub fn parse_cgroup_path(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.strip_prefix("0::")).map(str::trim).filter(|p| p.starts_with('/'))
}

/// The cgroup that `pid` is in, read from `cgroup_root` (`/sys/fs/cgroup`).
pub fn cgroup_of(proc_root: &Path, cgroup_root: &Path, pid: &str) -> Option<Cgroup> {
    let path = std::fs::read_to_string(proc_root.join(pid).join("cgroup")).ok()?;
    let dir = cgroup_root.join(parse_cgroup_path(&path)?.trim_start_matches('/'));
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok();
    Some(Cgroup {
        memory_bytes: read("memory.current")?.trim().parse().ok()?,
        cpu_secs: read("cpu.stat").and_then(|t| parse_cpu_stat(&t)).unwrap_or(0.0),
        processes: read("cgroup.procs").map(|t| t.lines().count() as u64).unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // A real line of a daemon: the name has a space and a parenthesis.
    const STAT: &str = "1234 (kagentd (x)) S 1 1234 1234 0 -1 4194560 31254 912 0 0 812 195 40 12 20 0 37 0 15681589 49283072 10751 18446744073709551615 1 1 0 0 0 0 0 4096 17 3 0 0 0 0 0";
    const STATUS: &str = "Name:\tkagentd\nVmPeak:\t  900000 kB\nVmRSS:\t   43008 kB\nThreads:\t37\n";

    #[test]
    fn parses_a_stat_line_with_a_hard_name() {
        let (u, s, cu, cs, threads, start) = parse_stat(STAT).unwrap();
        assert_eq!((u, s, cu, cs, threads), (8.12, 1.95, 0.4, 0.12, 37));
        assert_eq!(start, 156815.89);
        assert_eq!(parse_rss_kb(STATUS), Some(43008));
        assert_eq!(parse_stat("garbage"), None);
    }

    #[test]
    fn cgroup_files() {
        assert_eq!(parse_cpu_stat("usage_usec 4500000\nuser_usec 3000000\n"), Some(4.5));
        assert_eq!(parse_cgroup_path("0::/user.slice/x.scope\n"), Some("/user.slice/x.scope"));
        assert_eq!(parse_cgroup_path("12:cpu:/x\n"), None, "cgroup v1 has no 0:: line");
    }

    #[test]
    fn a_fake_proc_tree_is_sampled() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("77");
        std::fs::create_dir_all(p.join("fd")).unwrap();
        for i in 0..5 {
            std::fs::write(p.join("fd").join(i.to_string()), "").unwrap();
        }
        std::fs::write(p.join("stat"), STAT).unwrap();
        std::fs::write(p.join("status"), STATUS).unwrap();
        std::fs::write(d.path().join("uptime"), "157000.00 1.0\n").unwrap();
        let s = sample_at(d.path(), "77").unwrap();
        assert_eq!((s.rss_kb, s.threads, s.open_files), (43008, 37, 5));
        assert_eq!(s.cpu_secs, 8.12 + 1.95);
        assert!((s.uptime_secs - 184.11).abs() < 0.01, "{}", s.uptime_secs);
        // The real process reads too.
        let me = sample_self().unwrap();
        assert!(me.rss_kb > 0 && me.threads >= 1 && me.open_files >= 3);
    }

    #[test]
    fn a_cgroup_is_read_from_its_files() {
        let d = tempfile::tempdir().unwrap();
        let proc_root = d.path().join("proc");
        std::fs::create_dir_all(proc_root.join("9")).unwrap();
        std::fs::write(proc_root.join("9/cgroup"), "0::/a/w.scope\n").unwrap();
        let cg = d.path().join("cg/a/w.scope");
        std::fs::create_dir_all(&cg).unwrap();
        std::fs::write(cg.join("memory.current"), "1305000000\n").unwrap();
        std::fs::write(cg.join("cpu.stat"), "usage_usec 2500000\n").unwrap();
        std::fs::write(cg.join("cgroup.procs"), "9\n10\n11\n").unwrap();
        let c = cgroup_of(&proc_root, &d.path().join("cg"), "9").unwrap();
        assert_eq!(c, Cgroup { memory_bytes: 1_305_000_000, cpu_secs: 2.5, processes: 3 });
    }
}
