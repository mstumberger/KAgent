//! Whether another program has a conversation now (coders.md section 7.1, state `in use`): a process of this user that has its file
//! open (compared as canonical paths) or names its id on its command line, a Codex process that works in its folder, or a file written
//! in the last 120 seconds. Neither tool documents a lock, so this is KAgent's own guess, read from `/proc` only (no helper program is
//! started). A scan cut by its time limit holds everything: a resume is refused rather than run beside a writer it did not see.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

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
    /// Each process's program names (the base names of its first two arguments) and its working folder.
    procs: Vec<(Vec<String>, Option<PathBuf>)>,
    /// The scan stopped at its time limit.
    cut: bool,
}

impl Held {
    /// Read `proc` (`/proc`, a test's own folder): the open files under one of `roots`, and every command line.
    pub fn scan(proc: &Path, roots: &[PathBuf], deadline: Instant) -> Self {
        let mut held = Held::default();
        let me = std::process::id().to_string();
        let Ok(dir) = std::fs::read_dir(proc) else { return held };
        for entry in dir.flatten().take(MAX_PROCS) {
            if Instant::now() >= deadline {
                held.cut = true;
                return held;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.bytes().all(|b| b.is_ascii_digit()) || name == me {
                continue;
            }
            let pid = entry.path();
            if let Ok(raw) = std::fs::read(pid.join("cmdline")) {
                let names = raw.split(|b| *b == 0).take(2).map(|a| String::from_utf8_lossy(a).rsplit('/').next().unwrap_or_default().to_ascii_lowercase()).collect();
                held.procs.push((names, std::fs::read_link(pid.join("cwd")).ok()));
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

    /// Whether a process has `path` open (the same file by its canonical path) or names `id` on its command line.
    pub fn holds(&self, path: &Path, id: &str) -> bool {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.cut || self.files.contains(&canonical) || self.files.contains(path) || self.cmdlines.iter().any(|c| c.contains(id))
    }

    /// Whether a process of the program `tool` (`codex`, or a wrapper such as `node .../codex.js`) works in `folder` or below it.
    pub fn tool_in(&self, tool: &str, folder: &Path) -> bool {
        let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let named = |n: &String| n == tool || n.strip_prefix(tool).is_some_and(|rest| rest.starts_with('-') || rest.starts_with('.'));
        self.cut || self.procs.iter().any(|(names, cwd)| names.iter().any(named) && cwd.as_ref().is_some_and(|c| c.starts_with(&folder)))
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
        let held = Held::scan(&proc, std::slice::from_ref(&root), Instant::now() + Duration::from_secs(5));
        assert!(held.holds(&file, "0199a213-81c0-7800-8aa1-bbab2a035a53"), "the open file");
        assert!(held.holds(&root.join("other.jsonl"), "1234abcd-81c0-7800-8aa1-bbab2a035a53"), "the id on a command line, any case");
        assert!(!held.holds(&root.join("other.jsonl"), "ffffffff-81c0-7800-8aa1-bbab2a035a53"));
        assert!(recent(SystemTime::now()) && !recent(SystemTime::now() - Duration::from_secs(600)));
        assert!(Held::scan(&proc, std::slice::from_ref(&root), Instant::now()).holds(&root.join("other.jsonl"), "x"), "a scan cut by its time limit holds everything");
    }
}
