//! The run folder, the write-ahead journal and the lock of a migration (local-models.md section 13D.3). Every action has a line
//! `{seq, step, phase: "intent", data}` written and synced BEFORE it and `{seq, step, phase: "done" | "failed", data}` after; a line that
//! cannot be written stops the run before the next action. The folder is 0700, every file 0600. The journal holds refs, paths and
//! provider ids only, never a key.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{json, Value};

pub const LOCK: &str = "ollama.lock";

/// `<data>/migrations`.
pub fn root(data: &Path) -> PathBuf {
    data.join("migrations")
}

/// `ollama-<yyyymmdd-hhmmss>` with an optional `-<n>`: the only names a run folder has (checked before any path is made of an id).
pub fn valid_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("ollama-") else { return false };
    let (stamp, n) = match rest.get(15..) {
        Some("") => (rest, None),
        Some(tail) => match tail.strip_prefix('-') {
            Some(n) => (&rest[..15], Some(n)),
            None => return false,
        },
        None => return false,
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let stamp_ok = stamp.len() == 15 && digits(&stamp[..8]) && stamp.as_bytes()[8] == b'-' && digits(&stamp[9..]);
    stamp_ok && n.is_none_or(|n| digits(n) && n.len() <= 3)
}

/// A private folder (0700), made with that mode.
fn private_dir(p: &Path) -> std::io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(p)?;
    std::fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(0o700)) // not a program
}

/// A new run folder `<data>/migrations/ollama-<stamp>[-n]/` with its `backup/`: the id and the folder.
pub fn new_run(data: &Path) -> std::io::Result<(String, PathBuf)> {
    let root = root(data);
    private_dir(&root)?;
    let stamp = chrono::Local::now().format("ollama-%Y%m%d-%H%M%S").to_string();
    for n in 1..1000 {
        let id = if n == 1 { stamp.clone() } else { format!("{stamp}-{n}") };
        let dir = root.join(&id);
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {
                private_dir(&dir.join("backup"))?;
                return Ok((id, dir));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free name for a run folder"))
}

/// A file of the run, 0600, synced.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    kagent_core::atomic::write_with(path, bytes, kagent_core::atomic::Options::PRIVATE_SYNCED)
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Line {
    pub seq: u64,
    pub step: String,
    pub phase: String,
    #[serde(default)]
    pub data: Value,
}

/// Every line of a run's journal that reads (a cut last line is left out).
pub fn read(dir: &Path) -> Vec<Line> {
    std::fs::read_to_string(dir.join("journal.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The `done` line of an intent, when there is one.
pub fn outcome<'a>(lines: &'a [Line], seq: u64) -> Option<&'a Line> {
    lines.iter().find(|l| l.seq == seq && l.phase != "intent")
}

pub struct Journal {
    file: File,
    seq: u64,
}

impl Journal {
    /// The journal of the run folder `dir`, appended to (a continue or an undo goes on with the next number).
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        let seq = read(dir).iter().map(|l| l.seq).max().unwrap_or(0);
        let file = OpenOptions::new().create(true).append(true).mode(0o600).open(dir.join("journal.jsonl"))?;
        Ok(Self { file, seq })
    }

    fn put(&mut self, seq: u64, step: &str, phase: &str, data: Value) -> Result<(), String> {
        let mut line = json!({"seq": seq, "step": step, "phase": phase, "data": data}).to_string();
        line.push('\n');
        self.file.write_all(line.as_bytes()).and_then(|()| self.file.sync_data()).map_err(|e| format!("the journal could not be written ({e}): the run stops before the next step"))
    }

    /// The line before an action: its number.
    pub fn intent(&mut self, step: &str, data: Value) -> Result<u64, String> {
        self.seq += 1;
        self.put(self.seq, step, "intent", data)?;
        Ok(self.seq)
    }

    pub fn done(&mut self, seq: u64, step: &str, data: Value) -> Result<(), String> {
        self.put(seq, step, "done", data)
    }

    pub fn failed(&mut self, seq: u64, step: &str, data: Value) -> Result<(), String> {
        self.put(seq, step, "failed", data)
    }

    /// The last number written.
    pub fn seq(&self) -> u64 {
        self.seq
    }
}

/// `<data>/migrations/ollama.lock` while a run is active: made with `create_new`, holding `{pid, run, startedAt}`; removed when dropped.
pub struct Lock {
    path: PathBuf,
}

impl Lock {
    /// Take the lock. A lock of another process, or one of this process that no active run holds (`stale_ours`), is stale and removed
    /// with a log line; any other is a run that is active.
    pub fn take(data: &Path, run: &str, stale_ours: bool) -> Result<Lock, String> {
        let root = root(data);
        private_dir(&root).map_err(|e| format!("the migrations folder could not be made ({e})"))?;
        let path = root.join(LOCK);
        let body = json!({"pid": std::process::id(), "run": run, "startedAt": chrono::Utc::now().to_rfc3339()}).to_string();
        for _ in 0..2 {
            match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                Ok(mut f) => {
                    f.write_all(body.as_bytes()).and_then(|()| f.sync_all()).map_err(|e| format!("the lock could not be written ({e})"))?;
                    return Ok(Lock { path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let held: Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
                    let ours = held["pid"].as_u64() == Some(u64::from(std::process::id()));
                    if ours && !stale_ours {
                        return Err("a migration is running".into());
                    }
                    tracing::info!("a stale migration lock ({}) was removed", if ours { "of this daemon, no run holds it" } else { "of another process" });
                    let _ = std::fs::remove_file(&path);
                }
                Err(e) => return Err(format!("the lock could not be made ({e})")),
            }
        }
        Err("a migration is running".into())
    }

    /// The process ends as if killed (a test's injected stop): the lock stays behind.
    pub fn leak(self) {
        std::mem::forget(self);
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_ids_are_only_the_stamped_names() {
        for ok in ["ollama-20261223-013000", "ollama-20261223-013000-2", "ollama-20261223-013000-999"] {
            assert!(valid_id(ok), "{ok}");
        }
        for bad in ["", "ollama-", "ollama-2026122-013000", "ollama-20261223-01300x", "ollama-20261223-013000-", "ollama-20261223-013000-1000", "ollama-20261223-013000/..", "../ollama-20261223-013000", "ollama-20261223_013000", "x-20261223-013000"] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn the_journal_is_appended_line_by_line_and_private_and_a_cut_line_is_left_out() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let (id, dir) = new_run(d.path()).unwrap();
        assert!(valid_id(&id));
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(dir.join("backup")).unwrap().permissions().mode() & 0o777, 0o700);
        let mut j = Journal::open(&dir).unwrap();
        let s = j.intent("file", json!({"target": "/m/a.gguf"})).unwrap();
        j.done(s, "file", json!({"how": "link"})).unwrap();
        drop(j);
        assert_eq!(std::fs::metadata(dir.join("journal.jsonl")).unwrap().permissions().mode() & 0o777, 0o600);
        let mut j = Journal::open(&dir).unwrap();
        assert_eq!(j.intent("ref", json!({})).unwrap(), 2, "a reopened journal goes on with the next number");
        std::fs::OpenOptions::new().append(true).open(dir.join("journal.jsonl")).unwrap().write_all(b"{\"seq\": 3, \"st").unwrap();
        let lines = read(&dir);
        assert_eq!(lines.iter().map(|l| (l.seq, l.phase.as_str())).collect::<Vec<_>>(), vec![(1, "intent"), (1, "done"), (2, "intent")]);
        assert_eq!(outcome(&lines, 1).unwrap().data["how"], "link");
        assert!(outcome(&lines, 2).is_none());
        let (id2, _) = new_run(d.path()).unwrap();
        assert_ne!(id, id2, "two runs in one second get two folders");
    }

    #[test]
    fn the_lock_refuses_a_second_run_and_a_stale_one_is_removed() {
        let d = tempfile::tempdir().unwrap();
        let a = Lock::take(d.path(), "r1", false).unwrap();
        assert_eq!(Lock::take(d.path(), "r2", false).err().as_deref(), Some("a migration is running"));
        drop(a);
        assert!(!root(d.path()).join(LOCK).exists(), "dropped: gone");
        std::fs::write(root(d.path()).join(LOCK), json!({"pid": 1, "run": "old"}).to_string()).unwrap();
        let b = Lock::take(d.path(), "r3", false).unwrap();
        b.leak();
        assert!(Lock::take(d.path(), "r4", false).is_err(), "ours, and a run may hold it");
        assert!(Lock::take(d.path(), "r4", true).is_ok(), "ours with no run holding it: stale");
    }
}
