//! What is read of this PC (security-checks.md section 19.7 H2; security work): names of processes, the environment of the daemon's own
//! user's processes (through `host_env` only), the folder of a marked program and the loopback listeners. All below one folder, `/proc`,
//! which a test replaces. No program is started and no socket is opened. Every name and path read here is hostile data.

use std::collections::BTreeSet;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::host_env::{signs_of, EnvSigns};
use crate::local_models::runtime::detect::listening;

/// Processes of one pass; the rest is counted.
pub const PROCS_MAX: usize = 4096;
/// Of one environment.
pub const ENVIRON_MAX: usize = 128 * 1024;
/// A process name is at most 15 bytes; a kernel thread's can be longer.
const COMM_MAX: u64 = 64;
const TABLE_MAX: u64 = 4 * 1024 * 1024;

pub struct Root {
    dir: PathBuf,
    /// Only the environments of this user's processes are read.
    uid: u32,
    opened: AtomicUsize,
    #[cfg(test)]
    others: std::sync::Mutex<BTreeSet<u32>>,
}

/// Whether a mode is that of a regular file: no device, pipe, socket, link or folder.
pub fn regular(mode: u32) -> bool {
    mode & libc::S_IFMT == libc::S_IFREG
}

/// A regular file that was found and not yet opened.
pub struct Found(std::fs::File);

pub struct Process {
    pub pid: u32,
    /// As the program named itself: cleaned before it is shown.
    pub comm: String,
    /// `None`: another user's process, or one whose environment could not be opened.
    pub env: Option<EnvSigns>,
}

#[derive(Default)]
pub struct Seen {
    pub processes: Vec<Process>,
    /// Processes past `PROCS_MAX`.
    pub beyond: usize,
    /// Environments of our own user that could not be read.
    pub unread: usize,
}

impl Root {
    pub fn new(dir: PathBuf, uid: u32) -> Self {
        Self { dir, uid, opened: AtomicUsize::new(0), #[cfg(test)] others: Default::default() }
    }

    /// `/proc` and the daemon's own user.
    pub fn system() -> Self {
        // SAFETY: getuid cannot fail and touches no memory.
        Self::new(PathBuf::from("/proc"), unsafe { libc::getuid() })
    }

    /// How many files and folders were opened: nothing, while the switch is off.
    #[cfg(test)]
    pub fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    /// These count as another user's: a test cannot make files of one.
    #[cfg(test)]
    pub fn as_other(&self, pids: impl IntoIterator<Item = u32>) {
        self.others.lock().unwrap().extend(pids);
    }

    fn ours(&self, pid: u32) -> bool {
        #[cfg(test)]
        if self.others.lock().unwrap().contains(&pid) {
            return false;
        }
        self.note();
        std::fs::symlink_metadata(self.dir.join(pid.to_string())).is_ok_and(|m| m.uid() == self.uid)
    }

    fn note(&self) {
        self.opened.fetch_add(1, Ordering::SeqCst);
    }

    /// At most `max` bytes of a file below the root.
    fn read(&self, file: PathBuf, max: u64) -> std::io::Result<Vec<u8>> {
        self.note();
        let mut bytes = Vec::new();
        std::fs::File::open(self.dir.join(file))?.take(max).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    pub fn processes(&self, prefixes: &[&str]) -> Seen {
        self.note();
        let listed = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok());
        // Our own user's first, so that no number of other processes pushes one of them past the cap.
        let mut pids: Vec<(bool, u32)> = listed.map(|pid| (!self.ours(pid), pid)).collect();
        pids.sort_unstable();
        let mut seen = Seen { beyond: pids.len().saturating_sub(PROCS_MAX), ..Default::default() };
        for (other, pid) in pids.into_iter().take(PROCS_MAX) {
            let folder = PathBuf::from(pid.to_string());
            // A process that ended meanwhile is none.
            let Ok(comm) = self.read(folder.join("comm"), COMM_MAX) else { continue };
            let comm = String::from_utf8_lossy(&comm).trim_end_matches('\n').to_string();
            let env = (!other).then(|| self.environ(folder.join("environ"), prefixes)).and_then(|env| {
                seen.unread += usize::from(env.is_none());
                env
            });
            seen.processes.push(Process { pid, comm, env });
        }
        seen
    }

    /// The bytes live from the read to the end of `signs_of`. The error of the read is not kept.
    fn environ(&self, file: PathBuf, prefixes: &[&str]) -> Option<EnvSigns> {
        // One byte more than the cap tells a file that was cut.
        let mut bytes = self.read(file, ENVIRON_MAX as u64 + 1).ok()?;
        let cut = bytes.len() > ENVIRON_MAX;
        bytes.truncate(ENVIRON_MAX);
        Some(signs_of(bytes, cut, prefixes))
    }

    /// What a certificate variable names, when it is a regular file. `O_PATH` only finds the name: nothing is opened, so no pipe's
    /// writer goes on and no device is touched. The last component is not followed.
    pub fn find_file(&self, path: &Path) -> Option<Found> {
        self.note();
        let found = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_NOFOLLOW).open(path).ok()?;
        regular(found.metadata().ok()?.mode()).then_some(Found(found))
    }

    /// The bytes of a found file of at most `max` bytes, opened through its descriptor: the same file as was looked at.
    pub fn read_found(&self, found: &Found, max: u64) -> Option<Vec<u8>> {
        self.note();
        let at = format!("/proc/self/fd/{}", found.0.as_raw_fd());
        let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(at).ok()?;
        let mut bytes = Vec::new();
        file.take(max + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= max).then_some(bytes)
    }

    /// What a name is, without following it as a link.
    pub fn kind(&self, path: &Path) -> Option<std::fs::FileType> {
        self.note();
        std::fs::symlink_metadata(path).ok().map(|m| m.file_type())
    }

    /// The folder of a process's program: the parent of where `exe` points.
    pub fn program_folder(&self, pid: u32) -> Option<PathBuf> {
        self.note();
        let exe = std::fs::read_link(self.dir.join(pid.to_string()).join("exe")).ok()?;
        exe.is_absolute().then(|| exe.parent().map(PathBuf::from)).flatten()
    }

    /// The ports that listen on a loopback address.
    pub fn loopback_ports(&self) -> BTreeSet<u16> {
        ["net/tcp", "net/tcp6"]
            .iter()
            .filter_map(|table| self.read(PathBuf::from(table), TABLE_MAX).ok())
            .flat_map(|bytes| listening(&String::from_utf8_lossy(&bytes)).into_values())
            .filter(|at| at.ip().is_loopback())
            .map(|at| at.port())
            .collect()
    }
}
