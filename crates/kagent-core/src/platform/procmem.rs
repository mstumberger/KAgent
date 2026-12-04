//! Swap and memory per process, read from `/proc/<pid>/status` (docs/specs/health.md section 4.1).
//! File reads only: no program is started. A process that vanishes while it is read is skipped; one whose
//! status cannot be read is counted as "not readable", never as zero.

use std::collections::HashMap;
use std::path::Path;

/// The fields of one `/proc/<pid>/status` that matter here. `None` is a line that is not there
/// (a kernel thread has no address space and so no `VmRSS` and no `VmSwap`).
#[derive(Debug, Clone, PartialEq)]
pub struct StatusMem {
    pub name: String,
    pub rss_kb: Option<u64>,
    pub swap_kb: Option<u64>,
}

pub fn parse_status_mem(text: &str) -> Option<StatusMem> {
    let field = |k: &str| text.lines().find_map(|l| l.strip_prefix(k));
    let kb = |k: &str| field(k).and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse::<u64>().ok());
    let name = field("Name:")?.trim().to_string();
    Some(StatusMem { name, rss_kb: kb("VmRSS:"), swap_kb: kb("VmSwap:") })
}

/// One program: every process with the same `Name:` (the same naming the memory cause of the health check uses).
#[derive(Debug, Clone, PartialEq)]
pub struct SwapGroup {
    pub name: String,
    pub procs: u32,
    pub swap_kb: u64,
    pub rss_kb: u64,
    /// The process of the group that holds the most swap.
    pub top_pid: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SwapUse {
    /// Programs that hold swap, the most first.
    pub groups: Vec<SwapGroup>,
    /// The sum of `VmSwap` over the processes that could be read.
    pub sum_kb: u64,
    pub read: u32,
    /// Processes whose status could not be read or has no `VmSwap` although they hold memory.
    pub unreadable: u32,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
}

impl SwapUse {
    pub fn used_kb(&self) -> u64 {
        self.swap_total_kb.saturating_sub(self.swap_free_kb)
    }

    /// True when the per process sum and `SwapTotal - SwapFree` are far apart: swapped shared memory
    /// (tmpfs, shm) belongs to no process, and unreadable processes are not in the sum.
    pub fn sum_differs(&self) -> bool {
        let (used, sum) = (self.used_kb(), self.sum_kb);
        used.abs_diff(sum) > used / 10 + 65_536
    }
}

/// Reads every process below `proc_root` (`/proc`, or a temporary folder in a test) and `meminfo` beside them.
pub fn read_swap(proc_root: &Path) -> SwapUse {
    let mut out = SwapUse::default();
    if let Ok(t) = std::fs::read_to_string(proc_root.join("meminfo")) {
        let get = |k: &str| t.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        out.swap_total_kb = get("SwapTotal:");
        out.swap_free_kb = get("SwapFree:");
    }
    let Ok(rd) = std::fs::read_dir(proc_root) else { return out };
    let mut groups: HashMap<String, SwapGroup> = HashMap::new();
    let mut top: HashMap<String, u64> = HashMap::new();
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let text = match std::fs::read_to_string(e.path().join("status")) {
            Ok(t) => t,
            // Gone between the listing and the read: not a process any more.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                out.unreadable += 1;
                continue;
            }
        };
        let Some(m) = parse_status_mem(&text) else {
            out.unreadable += 1;
            continue;
        };
        if m.rss_kb.is_some() && m.swap_kb.is_none() {
            out.unreadable += 1;
            continue;
        }
        out.read += 1;
        let swap = m.swap_kb.unwrap_or(0);
        out.sum_kb += swap;
        if swap == 0 {
            continue;
        }
        let g = groups.entry(m.name.clone()).or_insert_with(|| SwapGroup { name: m.name.clone(), procs: 0, swap_kb: 0, rss_kb: 0, top_pid: pid });
        g.procs += 1;
        g.swap_kb += swap;
        g.rss_kb += m.rss_kb.unwrap_or(0);
        if swap > top.get(&m.name).copied().unwrap_or(0) {
            top.insert(m.name.clone(), swap);
            g.top_pid = pid;
        }
    }
    out.groups = groups.into_values().collect();
    out.groups.sort_by(|a, b| b.swap_kb.cmp(&a.swap_kb).then(a.name.cmp(&b.name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout of a real `/proc/<pid>/status` (Linux 6.x); the values are invented.
    pub const STATUS_IDE: &str = "Name:\tjava\nUmask:\t0022\nState:\tS (sleeping)\nTgid:\t4242\nUid:\t1000\t1000\t1000\t1000\nVmPeak:\t 9000000 kB\nVmSize:\t 8800000 kB\nVmRSS:\t 1500000 kB\nRssAnon:\t 1400000 kB\nVmSwap:\t  900000 kB\nThreads:\t55\n";
    pub const STATUS_KTHREAD: &str = "Name:\tkworker/0:1\nState:\tI (idle)\nTgid:\t77\nThreads:\t1\n";

    fn proc_with(files: &[(&str, &str)]) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("meminfo"), "MemTotal:       16000000 kB\nMemAvailable:   12000000 kB\nSwapTotal:       4000000 kB\nSwapFree:        2800000 kB\n").unwrap();
        for (pid, status) in files {
            std::fs::create_dir_all(tmp.path().join(pid)).unwrap();
            std::fs::write(tmp.path().join(pid).join("status"), status).unwrap();
        }
        std::fs::create_dir_all(tmp.path().join("self")).unwrap();
        tmp
    }

    #[test]
    fn the_status_of_a_real_layout_gives_name_memory_and_swap() {
        assert_eq!(parse_status_mem(STATUS_IDE), Some(StatusMem { name: "java".into(), rss_kb: Some(1_500_000), swap_kb: Some(900_000) }));
        assert_eq!(parse_status_mem(STATUS_KTHREAD), Some(StatusMem { name: "kworker/0:1".into(), rss_kb: None, swap_kb: None }));
        assert_eq!(parse_status_mem("State:\tS\n"), None);
    }

    #[test]
    fn programs_are_grouped_by_name_and_sorted_by_swap() {
        let small = STATUS_IDE.replace("900000", "100000").replace("java", "firefox");
        let second = STATUS_IDE.replace("900000", "300000");
        let tmp = proc_with(&[("10", STATUS_IDE), ("11", &second), ("12", &small), ("13", STATUS_KTHREAD)]);
        let u = read_swap(tmp.path());
        assert_eq!(u.groups.len(), 2);
        assert_eq!(u.groups[0], SwapGroup { name: "java".into(), procs: 2, swap_kb: 1_200_000, rss_kb: 3_000_000, top_pid: 10 });
        assert_eq!(u.groups[1].name, "firefox");
        assert_eq!((u.read, u.unreadable, u.sum_kb), (4, 0, 1_300_000));
        assert_eq!((u.swap_total_kb, u.used_kb()), (4_000_000, 1_200_000));
        assert!(!u.sum_differs());
    }

    #[test]
    fn a_status_that_cannot_be_read_is_counted_and_never_zero_swap() {
        use std::os::unix::fs::PermissionsExt;
        let no_swap_line = STATUS_IDE.replace("VmSwap:\t  900000 kB\n", "");
        let tmp = proc_with(&[("10", STATUS_IDE), ("11", &no_swap_line), ("12", "garbage\n"), ("13", STATUS_IDE)]);
        let locked = tmp.path().join("13/status");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let u = read_swap(tmp.path());
        // The test may run as root: then the locked file reads fine, and the other two are still counted.
        let root = std::fs::read_to_string(&locked).is_ok();
        assert_eq!(u.unreadable, if root { 2 } else { 3 });
        assert_eq!(u.read, if root { 2 } else { 1 });
        assert_eq!(u.groups[0].procs, if root { 2 } else { 1 });
        assert!(u.sum_differs(), "900000 kB of 1200000 kB in use is not the whole: {u:?}");
    }

    #[test]
    fn a_process_that_vanished_is_skipped_and_a_missing_proc_gives_nothing() {
        let tmp = proc_with(&[("10", STATUS_IDE)]);
        std::fs::create_dir_all(tmp.path().join("11")).unwrap(); // listed, but its status is gone
        let u = read_swap(tmp.path());
        assert_eq!((u.read, u.unreadable), (1, 0));
        assert_eq!(read_swap(&tmp.path().join("nowhere")), SwapUse::default());
    }
}
