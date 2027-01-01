//! A fake `/proc` for the signs on this PC: made of folders and files of a temporary folder, never the machine's own.

use std::os::unix::fs::{symlink, MetadataExt};
use std::path::{Path, PathBuf};

use super::host_read::Root;

pub struct Fake {
    pub dir: tempfile::TempDir,
}

/// The bytes of an environment as the kernel gives them.
pub fn environ(vars: &[(&str, &str)]) -> Vec<u8> {
    vars.iter().flat_map(|(n, v)| format!("{n}={v}\0").into_bytes()).collect()
}

/// A row of `net/tcp` (proc(5), from documentation, not recorded): the address as the kernel writes it, little-endian words.
pub fn listen_row(address: &str, port: u16, inode: u32) -> String {
    format!("   0: {address}:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 {inode} 1 0000000000000000 100 0 0 10 0\n")
}

pub const LOOPBACK: &str = "0100007F";
pub const EVERYWHERE: &str = "00000000";
const HEADER: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

impl Fake {
    pub fn new() -> Self {
        let dir = tempfile::Builder::new().prefix("kagent-s6b-").tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("proc/net")).unwrap();
        let fake = Self { dir };
        fake.listeners(&[]);
        fake
    }

    pub fn proc(&self) -> PathBuf {
        self.dir.path().join("proc")
    }

    /// The user that owns the files of this test.
    pub fn uid(&self) -> u32 {
        std::fs::metadata(self.dir.path()).unwrap().uid()
    }

    pub fn root(&self) -> Root {
        Root::new(self.proc(), self.uid())
    }

    pub fn process(&self, pid: u32, comm: &str, vars: &[(&str, &str)]) {
        let folder = self.proc().join(pid.to_string());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("comm"), format!("{comm}\n")).unwrap();
        std::fs::write(folder.join("environ"), environ(vars)).unwrap();
    }

    /// `exe` of a process points at this file.
    pub fn exe(&self, pid: u32, program: &Path) {
        symlink(program, self.proc().join(pid.to_string()).join("exe")).unwrap();
    }

    pub fn listeners(&self, at: &[(&str, u16)]) {
        let rows: String = at.iter().enumerate().map(|(i, (address, port))| listen_row(address, *port, 100 + i as u32)).collect();
        std::fs::write(self.proc().join("net/tcp"), format!("{HEADER}{rows}")).unwrap();
    }
}
