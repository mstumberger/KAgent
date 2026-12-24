//! The one usage scan of this daemon run: its progress while it runs and its result afterwards (in memory; a restart forgets it).
//! `start` is the only way a scan begins; the Disk page and nothing else calls it, on a click.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::usage::{self, Options, Probe, Progress, RealProbe, Usage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub phase: Phase,
    pub root: String,
    pub entries: u64,
    pub bytes: u64,
    pub current: String,
    pub error: Option<String>,
    pub result: Option<Usage>,
}

struct Slot {
    phase: Phase,
    root: String,
    progress: Arc<Progress>,
    error: Option<String>,
    result: Option<Usage>,
}

static SLOT: Mutex<Option<Slot>> = Mutex::new(None);

pub fn status() -> Status {
    let g = SLOT.lock().unwrap();
    match g.as_ref() {
        None => Status { phase: Phase::Idle, root: String::new(), entries: 0, bytes: 0, current: String::new(), error: None, result: None },
        Some(s) => Status {
            phase: s.phase,
            root: s.root.clone(),
            entries: s.progress.entries.load(Ordering::Relaxed),
            bytes: s.progress.bytes.load(Ordering::Relaxed),
            current: s.progress.current.lock().map(|c| c.clone()).unwrap_or_default(),
            error: s.error.clone(),
            result: s.result.clone(),
        },
    }
}

/// The last finished scan, for the agent's `health disk`.
pub fn last_usage() -> Option<Usage> {
    SLOT.lock().unwrap().as_ref().and_then(|s| s.result.clone())
}

pub fn cancel() {
    if let Some(s) = SLOT.lock().unwrap().as_ref().filter(|s| s.phase == Phase::Running) {
        s.progress.cancel.store(true, Ordering::Relaxed);
    }
}

/// `renice` and `ionice` of this thread: the walk runs at idle CPU and IO priority (no libc dependency for `setpriority`).
pub(crate) fn be_polite() {
    let Some(tid) = std::fs::read_link("/proc/thread-self").ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())) else { return };
    let quiet = || (std::process::Stdio::null(), std::process::Stdio::null(), std::process::Stdio::null());
    let (i, o, e) = quiet();
    let _ = crate::footprint::std_command("renice").args(["-n", "19", "-p", &tid]).stdin(i).stdout(o).stderr(e).status();
    let (i, o, e) = quiet();
    let _ = crate::footprint::std_command("ionice").args(["-c", "3", "-p", &tid]).stdin(i).stdout(o).stderr(e).status();
}

/// Begin a scan of `path` (the home or below it). One at a time. `polite`: renice and ionice the thread (off in tests).
pub fn start(path: Option<&str>, depth: usize, home: &Path, polite: bool) -> Result<PathBuf, String> {
    start_with(path, depth, home, polite, Arc::new(RealProbe), None)
}

pub fn start_with(path: Option<&str>, depth: usize, home: &Path, polite: bool, probe: Arc<dyn Probe>, limit: Option<std::time::Duration>) -> Result<PathBuf, String> {
    let root = usage::resolve_root(path, home)?;
    let progress = Arc::new(Progress::default());
    {
        let mut g = SLOT.lock().unwrap();
        if g.as_ref().is_some_and(|s| s.phase == Phase::Running) {
            return Err("a scan is already running".into());
        }
        *g = Some(Slot { phase: Phase::Running, root: root.display().to_string(), progress: progress.clone(), error: None, result: g.as_ref().and_then(|s| s.result.clone()) });
    }
    let mut opts = Options::new(depth);
    opts.only_uid = std::fs::metadata("/proc/self").ok().map(|m| std::os::unix::fs::MetadataExt::uid(&m));
    opts.virtual_mounts = usage::virtual_mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default());
    if let Some(l) = limit {
        opts.limit = l;
    }
    let scan_root = root.clone();
    // A thread of its own with a big stack: the walk recurses, one frame per level of the tree.
    let spawned = std::thread::Builder::new().name("disk-usage".into()).stack_size(16 << 20).spawn(move || {
        if polite {
            be_polite();
        }
        let out = usage::scan(&scan_root, &opts, probe.as_ref(), &progress);
        let mut g = SLOT.lock().unwrap();
        if let Some(s) = g.as_mut() {
            match out {
                Ok(u) => (s.phase, s.result, s.error) = (Phase::Done, Some(u), None),
                Err(e) => (s.phase, s.error) = (Phase::Failed, Some(e)),
            }
        }
    });
    if let Err(e) = spawned {
        if let Some(s) = SLOT.lock().unwrap().as_mut() {
            (s.phase, s.error) = (Phase::Failed, Some(e.to_string()));
        }
        return Err(format!("the scan thread did not start: {e}"));
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_done() -> Status {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let s = status();
            if s.phase != Phase::Running || Instant::now() > end {
                return s;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // One test: the state is process-wide.
    #[test]
    fn one_scan_at_a_time_a_result_and_the_refusals() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("a")).unwrap();
        std::fs::write(home.path().join("a/f"), vec![1u8; 100_000]).unwrap();
        assert!(start(Some("/etc"), 2, home.path(), false).is_err(), "outside the home: refused");
        assert_eq!(status().phase, Phase::Idle);
        let root = start(None, 2, home.path(), false).unwrap();
        assert_eq!(root, home.path().canonicalize().unwrap());
        let done = wait_done();
        assert_eq!(done.phase, Phase::Done, "{:?}", done.error);
        let u = done.result.unwrap();
        assert!(u.tree.bytes >= 100_000 && !u.partial);
        assert_eq!(last_usage().unwrap().root, u.root);
        // A second scan keeps the first result while it runs, and a cancel makes it partial.
        let slow = start_with(None, 2, home.path(), false, Arc::new(RealProbe), Some(Duration::ZERO)).unwrap();
        assert_eq!(slow, root);
        assert!(wait_done().result.unwrap().partial);
        cancel();
    }
}
