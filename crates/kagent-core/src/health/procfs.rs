//! What live processes hold, the biggest processes, and the entries of the RAM-backed folders.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::guard;
use super::model::*;
use super::parse;
use super::walk;

/// The paths live processes hold: their working folder, executable, open files and mapped files.
#[derive(Debug, Clone, Default)]
pub struct Holders {
    pub paths: Vec<(u32, PathBuf)>,
}

impl Holders {
    pub fn read(proc_root: &Path) -> Holders {
        let mut paths = Vec::new();
        let Ok(rd) = std::fs::read_dir(proc_root) else { return Holders::default() };
        for e in rd.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let dir = e.path();
            let link = |p: PathBuf| std::fs::read_link(p).ok().map(|l| PathBuf::from(l.to_string_lossy().trim_end_matches(" (deleted)").to_string()));
            for name in ["cwd", "exe", "root"] {
                if let Some(l) = link(dir.join(name)) {
                    paths.push((pid, l));
                }
            }
            if let Ok(fds) = std::fs::read_dir(dir.join("fd")) {
                for fd in fds.flatten() {
                    if let Some(l) = link(fd.path()) {
                        paths.push((pid, l));
                    }
                }
            }
            if let Ok(maps) = std::fs::read_to_string(dir.join("maps")) {
                for p in parse::parse_maps_paths(&maps) {
                    paths.push((pid, p));
                }
            }
        }
        paths.sort();
        paths.dedup();
        Holders { paths }
    }

    pub fn holding(&self, folder: &Path) -> Vec<u32> {
        guard::is_held(folder, &self.paths)
    }
}

/// The largest processes by resident memory.
pub fn read_procs(proc_root: &Path, top: usize) -> Vec<ProcMem> {
    let mut v: Vec<ProcMem> = std::fs::read_dir(proc_root)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let pid = e.file_name().to_str()?.parse::<u32>().ok()?;
                    parse::parse_status_rss(pid, &std::fs::read_to_string(e.path().join("status")).ok()?)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|a| std::cmp::Reverse(a.rss_kb));
    v.truncate(top);
    v
}

/// The entries directly in the RAM-backed roots, with owner, size, pattern and who holds them.
pub fn read_ram_entries(roots: &[PathBuf], holders: &Holders, deadline: Instant) -> Vec<RamEntry> {
    let mut out = Vec::new();
    for root in roots {
        let Ok(rd) = std::fs::read_dir(root) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            out.push(RamEntry {
                bytes: walk::size_of(&p, Some(deadline)).bytes,
                uid: m.uid(),
                is_dir: m.is_dir(),
                is_symlink: m.file_type().is_symlink(),
                pattern: guard::leftover_pattern(&name).map(String::from),
                prefix: guard::name_prefix(&name),
                held_by: holders.holding(&p),
                path: p,
            });
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    out
}

/// A fresh deadline for a collector.
pub fn within(secs: u64) -> Instant {
    Instant::now() + Duration::from_secs(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake /proc: pid 42 has its cwd in the folder, pid 43 maps a file below another.
    fn fake_proc(root: &Path, held: &Path, other: &Path) {
        std::fs::create_dir_all(root.join("42")).unwrap();
        std::os::unix::fs::symlink(held, root.join("42/cwd")).unwrap();
        std::fs::create_dir_all(root.join("43")).unwrap();
        std::fs::write(root.join("43/maps"), format!("7f00-7f01 r--p 00000000 08:01 99     {}/lib.so\n", other.display())).unwrap();
        std::fs::write(root.join("42/status"), "Name:\tidea\nVmRSS:\t   2048 kB\n").unwrap();
        std::fs::write(root.join("43/status"), "Name:\tsmall\nVmRSS:\t   10 kB\n").unwrap();
        std::fs::create_dir_all(root.join("self")).unwrap();
    }

    #[test]
    fn a_folder_with_a_process_in_it_is_held_and_one_with_a_mapped_file_too() {
        let tmp = tempfile::tempdir().unwrap();
        let ram = tmp.path().join("ram");
        let (a, b, c) = (ram.join("puppeteer_dev_a"), ram.join("puppeteer_dev_b"), ram.join("puppeteer_dev_c"));
        for d in [&a, &b, &c] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(c.join("f"), vec![0u8; 4096]).unwrap();
        let proc = tmp.path().join("proc");
        fake_proc(&proc, &a, &b);
        let holders = Holders::read(&proc);
        let rows = read_ram_entries(&[ram], &holders, within(5));
        let by = |n: &str| rows.iter().find(|r| r.path.ends_with(n)).unwrap();
        assert_eq!(by("puppeteer_dev_a").held_by, vec![42]);
        assert_eq!(by("puppeteer_dev_b").held_by, vec![43]);
        assert!(by("puppeteer_dev_c").held_by.is_empty());
        assert_eq!(by("puppeteer_dev_c").pattern.as_deref(), Some("puppeteer"));
        let procs = read_procs(&proc, 5);
        assert_eq!((procs[0].name.as_str(), procs[0].rss_kb), ("idea", 2048));
    }
}
