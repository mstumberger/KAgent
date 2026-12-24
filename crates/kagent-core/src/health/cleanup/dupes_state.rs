//! The one duplicate-model-files search of this daemon run: its progress while it runs and its result afterwards (in memory; a restart
//! forgets it). `start` is the only way a search begins; the Disk page's button calls it, on the owner's click, and nothing else does
//! (no start at daemon start, no timer, no agent tool). It reads files and writes nothing.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::dupes::{self, Progress, Report, Root};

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
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub files_total: u64,
    pub files_done: u64,
    pub current: String,
    pub error: Option<String>,
    pub result: Option<Report>,
}

struct Slot {
    phase: Phase,
    progress: Arc<Progress>,
    error: Option<String>,
    result: Option<Report>,
}

static SLOT: Mutex<Option<Slot>> = Mutex::new(None);

pub fn status() -> Status {
    let g = SLOT.lock().unwrap();
    match g.as_ref() {
        None => Status { phase: Phase::Idle, total_bytes: 0, done_bytes: 0, files_total: 0, files_done: 0, current: String::new(), error: None, result: None },
        Some(s) => Status {
            phase: s.phase,
            total_bytes: s.progress.total_bytes.load(Ordering::Relaxed),
            done_bytes: s.progress.done_bytes.load(Ordering::Relaxed),
            files_total: s.progress.files_total.load(Ordering::Relaxed),
            files_done: s.progress.files_done.load(Ordering::Relaxed),
            current: s.progress.current.lock().map(|c| c.clone()).unwrap_or_default(),
            error: s.error.clone(),
            result: s.result.clone(),
        },
    }
}

/// Stop a running search: it ends within one read chunk and keeps what it had found.
pub fn cancel() {
    if let Some(s) = SLOT.lock().unwrap().as_ref().filter(|s| s.phase == Phase::Running) {
        s.progress.cancel.store(true, Ordering::Relaxed);
    }
}

/// Begin a search of `roots` on a thread of its own. One at a time. `polite`: renice and ionice the thread (off in tests).
pub fn start(roots: Vec<Root>, polite: bool) -> Result<(), String> {
    let progress = Arc::new(Progress::default());
    {
        let mut g = SLOT.lock().unwrap();
        if g.as_ref().is_some_and(|s| s.phase == Phase::Running) {
            return Err("a search is already running".into());
        }
        *g = Some(Slot { phase: Phase::Running, progress: progress.clone(), error: None, result: None });
    }
    let p = progress.clone();
    let spawned = std::thread::Builder::new().name("model-dupes".into()).spawn(move || {
        if polite {
            crate::health::usage_state::be_polite();
        }
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dupes::search(roots, &p)));
        if let Some(s) = SLOT.lock().unwrap().as_mut() {
            match out {
                Ok(r) => (s.phase, s.result) = (Phase::Done, Some(r)),
                Err(_) => (s.phase, s.error) = (Phase::Failed, Some("the search stopped on an internal error".into())),
            }
        }
    });
    if let Err(e) = spawned {
        if let Some(s) = SLOT.lock().unwrap().as_mut() {
            (s.phase, s.error) = (Phase::Failed, Some(e.to_string()));
        }
        return Err(format!("the search thread did not start: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    // One test: the state is process-wide.
    #[test]
    fn one_search_at_a_time_and_a_result_after() {
        assert_eq!(status().phase, Phase::Idle);
        cancel(); // nothing runs: no effect
        *SLOT.lock().unwrap() = Some(Slot { phase: Phase::Running, progress: Arc::new(Progress::default()), error: None, result: None });
        assert_eq!(start(Vec::new(), false).unwrap_err(), "a search is already running");
        cancel();
        assert!(SLOT.lock().unwrap().as_ref().unwrap().progress.cancel.load(Ordering::Relaxed), "a running search is told to stop");
        *SLOT.lock().unwrap() = None;
        start(vec![Root::Unavailable { path: "/x".into(), reason: "not mounted".into() }], false).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while status().phase == Phase::Running && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        let s = status();
        assert_eq!(s.phase, Phase::Done);
        assert_eq!(s.result.unwrap().skipped[0].reason, "not mounted");
        assert!(start(Vec::new(), false).is_ok(), "a finished search does not block the next");
    }
}
