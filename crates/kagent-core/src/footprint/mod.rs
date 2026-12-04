//! What the daemon costs (docs/specs/footprint.md): a counter of the programs it starts, a reading of its own
//! CPU time, memory, files and threads from `/proc`, and the budgets those numbers are checked against.

pub mod budget;
pub mod growth;
pub mod procfs;

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsStr;
use std::sync::Mutex;

use serde::Serialize;

const KEEP_SECS: i64 = 3600;
const KEEP_MAX: usize = 20_000;

/// The starts of one hour, newest last (unix seconds, program), and the totals.
#[derive(Default)]
struct Log {
    recent: VecDeque<(i64, String)>,
    total: BTreeMap<String, u64>,
}

impl Log {
    fn note(&mut self, now: i64, program: &str) {
        self.recent.push_back((now, program.to_string()));
        while self.recent.front().is_some_and(|(t, _)| now - t > KEEP_SECS) || self.recent.len() > KEEP_MAX {
            self.recent.pop_front();
        }
        *self.total.entry(program.to_string()).or_default() += 1;
    }

    fn report(&self, now: i64) -> SpawnReport {
        let mut r = SpawnReport { total: self.total.clone(), ..Default::default() };
        for (t, p) in &self.recent {
            if now - t <= KEEP_SECS {
                *r.last_hour.entry(p.clone()).or_default() += 1;
            }
            if now - t <= 60 {
                *r.last_minute.entry(p.clone()).or_default() += 1;
            }
        }
        r
    }
}

static LOG: Mutex<Log> = Mutex::new(Log { recent: VecDeque::new(), total: BTreeMap::new() });

/// The programs that only wrap another one: the counter names what they run.
const WRAPPERS: [&str; 5] = ["nice", "ionice", "env", "timeout", "systemd-run"];

fn base_name(p: &OsStr) -> String {
    std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// A program is about to be started. Call it at the spawn site, with the program (a path or a name).
pub fn note_spawn(program: impl AsRef<OsStr>) {
    LOG.lock().unwrap().note(chrono::Utc::now().timestamp(), &base_name(program.as_ref()));
}

/// The same for an argv: a wrapper (`nice -n 19 find`) is counted as the program it runs.
pub fn note_argv(argv: &[String]) {
    let mut i = 0;
    while i < argv.len() && WRAPPERS.contains(&base_name(argv[i].as_ref()).as_str()) {
        i += 1;
        while i < argv.len() && argv[i].starts_with('-') {
            i += 1 + usize::from(matches!(argv[i].as_str(), "-n" | "-c"));
        }
    }
    if let Some(p) = argv.get(i).or(argv.first()) {
        note_spawn(p);
    }
}

/// A `std` command, counted.
pub fn std_command<S: AsRef<OsStr>>(program: S) -> std::process::Command {
    note_spawn(program.as_ref());
    std::process::Command::new(program)
}

/// A `tokio` command, counted.
pub fn tokio_command<S: AsRef<OsStr>>(program: S) -> tokio::process::Command {
    note_spawn(program.as_ref());
    tokio::process::Command::new(program)
}

/// Programs started, by name.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpawnReport {
    pub last_minute: BTreeMap<String, u64>,
    pub last_hour: BTreeMap<String, u64>,
    /// Since the daemon started.
    pub total: BTreeMap<String, u64>,
}

impl SpawnReport {
    pub fn minute_count(&self) -> u64 {
        self.last_minute.values().sum()
    }
    pub fn hour_count(&self) -> u64 {
        self.last_hour.values().sum()
    }
    pub fn total_count(&self) -> u64 {
        self.total.values().sum()
    }
}

pub fn spawn_report() -> SpawnReport {
    LOG.lock().unwrap().report(chrono::Utc::now().timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_counter_names_programs_and_ages_them_out() {
        let mut log = Log::default();
        let t0 = 1_000_000;
        log.note(t0, "sensors");
        log.note(t0 + 30, "sensors");
        log.note(t0 + 90, "df");
        let r = log.report(t0 + 100);
        assert_eq!(r.last_minute, BTreeMap::from([("df".to_string(), 1)]), "only the start 10 s ago is in the last minute");
        assert_eq!(r.last_hour["sensors"], 2);
        assert_eq!(r.hour_count(), 3);
        assert_eq!(r.total_count(), 3);
        assert_eq!(log.report(t0 + 3650).last_hour.len(), 1, "the starts older than an hour fall out of the hour");
        log.note(t0 + 7200, "x");
        assert_eq!(log.recent.len(), 1, "the log keeps an hour");
        assert_eq!(log.report(t0 + 7200).total_count(), 4, "the totals keep everything");
    }

    #[test]
    fn a_path_is_its_file_name_and_a_wrapper_is_the_program_it_runs() {
        // The log is process-wide and other tests start programs too: only these names are looked at.
        note_spawn("/usr/bin/nvidia-smi-test");
        note_argv(&["nice".into(), "-n".into(), "19".into(), "ionice".into(), "-c".into(), "3".into(), "findtest".into(), "/usr".into()]);
        note_argv(&["env".into(), "-i".into(), "gittest".into(), "status".into()]);
        let total = spawn_report().total;
        assert_eq!(total["nvidia-smi-test"], 1);
        assert_eq!(total["findtest"], 1, "{total:?}");
        assert_eq!(total["gittest"], 1, "{total:?}");
    }
}
