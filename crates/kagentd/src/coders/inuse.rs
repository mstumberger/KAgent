//! Whether another program has a conversation now (coders.md section 7.1, state `in use`): a process of this user that has its file
//! open or names its id on its command line, or a file written in the last 120 seconds. Neither tool documents a lock, so this is
//! KAgent's own guess, read from `/proc` only (no helper program is started).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A file written this recently belongs to a conversation going on now.
pub const RECENT: Duration = Duration::from_secs(120);
/// At most this many processes and open files of each are looked at.
const MAX_PROCS: usize = 4096;
const MAX_FDS: usize = 2048;

/// What the processes of this machine hold: the files they have open under the tools' homes, and their command lines.
#[derive(Debug, Default)]
pub struct Held {
    files: HashSet<PathBuf>,
    cmdlines: Vec<String>,
}

impl Held {
    /// Read `proc` (`/proc`, a test's own folder): the open files under one of `roots`, and every command line.
    pub fn scan(proc: &Path, roots: &[PathBuf]) -> Self {
        let mut held = Held::default();
        let me = std::process::id().to_string();
        let Ok(dir) = std::fs::read_dir(proc) else { return held };
        for entry in dir.flatten().take(MAX_PROCS) {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.bytes().all(|b| b.is_ascii_digit()) || name == me {
                continue;
            }
            let pid = entry.path();
            if let Ok(raw) = std::fs::read(pid.join("cmdline")) {
                held.cmdlines.push(String::from_utf8_lossy(&raw).replace('\0', " ").to_ascii_lowercase());
            }
            if let Ok(fds) = std::fs::read_dir(pid.join("fd")) {
                for fd in fds.flatten().take(MAX_FDS) {
                    if let Ok(target) = std::fs::read_link(fd.path()) {
                        if roots.iter().any(|r| target.starts_with(r)) {
                            held.files.insert(target);
                        }
                    }
                }
            }
        }
        held
    }

    /// Whether a process has `path` open or names `id` on its command line.
    pub fn holds(&self, path: &Path, id: &str) -> bool {
        self.files.contains(path) || self.cmdlines.iter().any(|c| c.contains(id))
    }
}

/// Whether a file was written within `RECENT` of now.
pub fn recent(modified: SystemTime) -> bool {
    SystemTime::now().duration_since(modified).is_ok_and(|age| age < RECENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_has_the_file_open_or_names_the_id_holds_it() {
        let dir = tempfile::tempdir().unwrap();
        let (proc, root) = (dir.path().join("proc"), dir.path().join("home/.claude/projects"));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("0199a213-81c0-7800-8aa1-bbab2a035a53.jsonl");
        std::fs::write(&file, "{}").unwrap();
        std::fs::create_dir_all(proc.join("41/fd")).unwrap();
        std::os::unix::fs::symlink(&file, proc.join("41/fd/3")).unwrap();
        std::fs::write(proc.join("41/cmdline"), b"node\0cli.js\0").unwrap();
        std::fs::create_dir_all(proc.join("42")).unwrap();
        std::fs::write(proc.join("42/cmdline"), b"codex\0resume\x001234ABCD-81c0-7800-8aa1-bbab2a035a53\0").unwrap();
        std::fs::create_dir_all(proc.join("self")).unwrap();
        let held = Held::scan(&proc, std::slice::from_ref(&root));
        assert!(held.holds(&file, "0199a213-81c0-7800-8aa1-bbab2a035a53"), "the open file");
        assert!(held.holds(&root.join("other.jsonl"), "1234abcd-81c0-7800-8aa1-bbab2a035a53"), "the id on a command line, any case");
        assert!(!held.holds(&root.join("other.jsonl"), "ffffffff-81c0-7800-8aa1-bbab2a035a53"));
        assert!(recent(SystemTime::now()) && !recent(SystemTime::now() - Duration::from_secs(600)));
    }
}
