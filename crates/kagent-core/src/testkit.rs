//! Test-only helpers shared by every crate's tests (feature `testkit`, always on under `cfg(test)`).
//! Nothing here is in the release binary.

use std::io::{ErrorKind, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

/// Writes `body` to `path` and makes it executable (mode 755), the way a test makes a fake program.
///
/// The writing is done by a short-lived `sh` child, so the test process never holds a write
/// descriptor to the file. A test that wrote the file itself and ran it at once got "Text file
/// busy" (ETXTBSY, os error 26) at times: another test thread of the same binary forks in between,
/// and its child keeps the script's write descriptor open until its own exec. A rename does not
/// help (the busy state belongs to the inode). Every fake program in a test goes through this
/// function; a guard test (`tests/testprog_guard.rs`) fails on one that does not.
pub fn write_program(path: impl AsRef<Path>, body: impl AsRef<[u8]>) {
    let path = path.as_ref();
    let mut child = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("write_program: cannot start /bin/sh for {}: {e}", path.display()));
    let mut stdin = child.stdin.take().expect("write_program: piped stdin");
    let sent = stdin.write_all(body.as_ref());
    drop(stdin);
    let status = child.wait().unwrap_or_else(|e| panic!("write_program: waiting for the writer of {} failed: {e}", path.display()));
    assert!(status.success(), "write_program: the writer of {} failed ({status}); is its folder there?", path.display());
    sent.unwrap_or_else(|e| panic!("write_program: sending the body of {} failed: {e}", path.display()));
}

/// A port of 127.0.0.1 for a program that a test starts and that binds it a moment later.
///
/// Nothing here ever binds the port to try it. A listener that is opened and dropped can live on: while it is open another thread of the test
/// process starts a program, and that child holds a copy of it until its own exec (the hole of `write_program`, for a socket). The next
/// bind then gets "Address already in use". So the kernel's list of sockets is read instead, and the port is claimed: an abstract unix
/// socket with the port in its name, open until this process ends. No other process that asks here gets that port, no file is left, and a copy
/// of the claim in a child does no harm.
///
/// The ports lie below the range the kernel hands out by itself (32768 and up on Linux), which any program or outgoing connection can get,
/// and below the ports of `scripts/gate_suites.py` (20000 to 31999). No fixed number that a test or a program of ours means by itself lies in
/// it: 17878 is the daemon's port in the Gateway's tests, 11434 is Ollama's.
pub fn spare_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static CLAIMS: Mutex<Vec<UnixListener>> = Mutex::new(Vec::new());
    const FIRST: u32 = 12_000;
    const COUNT: u32 = 5_000;
    for _ in 0..COUNT {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = (FIRST + (std::process::id().wrapping_mul(64).wrapping_add(n)) % COUNT) as u16;
        let Some(claim) = claim(port) else { continue };
        if !in_use(port) {
            CLAIMS.lock().unwrap().push(claim);
            return port;
        }
    }
    panic!("spare_port: every port from {FIRST} on is taken");
}

/// The claim of `port`, or `None` when a process has it already.
fn claim(port: u16) -> Option<UnixListener> {
    let name = SocketAddr::from_abstract_name(format!("kagent-test-port-{port}")).expect("an abstract name");
    match UnixListener::bind_addr(&name) {
        Ok(claim) => Some(claim),
        Err(e) if e.kind() == ErrorKind::AddrInUse => None,
        Err(e) => panic!("spare_port: claiming {port} failed: {e}"),
    }
}

/// Whether a TCP socket of this machine, in any state, has `port` as its own.
fn in_use(port: u16) -> bool {
    let own = format!(":{port:04X}");
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|list| match std::fs::read_to_string(list) {
        Ok(text) => text.lines().skip(1).any(|l| l.split_whitespace().nth(1).is_some_and(|a| a.ends_with(&own))),
        Err(e) if e.kind() == ErrorKind::NotFound && list.ends_with('6') => false, // a kernel without IPv6
        Err(e) => panic!("spare_port: reading {list} failed: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn a_program_is_written_executable_and_runs_at_once() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("hello");
        write_program(&p, "#!/bin/sh\necho hi\n");
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o755);
        let out = Command::new(&p).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "hi\n");
    }

    #[test]
    fn a_program_overwrites_an_older_one() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x");
        write_program(&p, "#!/bin/sh\necho one\n");
        write_program(&p, "#!/bin/sh\necho two\n");
        assert_eq!(String::from_utf8_lossy(&Command::new(&p).output().unwrap().stdout), "two\n");
    }

    #[test]
    fn a_spare_port_is_given_once_is_free_and_is_none_the_kernel_hands_out() {
        let ports: Vec<u16> = (0..50).map(|_| spare_port()).collect();
        let distinct: std::collections::BTreeSet<u16> = ports.iter().copied().collect();
        assert_eq!(distinct.len(), ports.len(), "{ports:?}");
        let range = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range").unwrap();
        let first: u16 = range.split_whitespace().next().unwrap().parse().unwrap();
        assert!(ports.iter().all(|p| (12_000..17_000).contains(p) && *p < first), "{ports:?}, the kernel's start at {first}");
    }

    #[test]
    fn a_port_somebody_listens_on_counts_as_in_use() {
        let port = spare_port();
        assert!(!in_use(port));
        let _held = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
        assert!(in_use(port));
    }

    #[test]
    fn a_port_given_out_stays_claimed_for_every_other_process() {
        assert!(claim(spare_port()).is_none());
    }

    /// The old helper opened a listener to try the port: 1 port in 30 was still held by a child of another thread at the next bind.
    #[test]
    fn a_spare_port_can_be_bound_at_once_while_other_threads_start_programs() {
        let done = AtomicBool::new(false);
        let failed: Vec<String> = std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        assert!(Command::new("/bin/true").status().unwrap().success());
                    }
                });
            }
            let failed = (0..150).map(|_| spare_port()).filter_map(|p| TcpListener::bind((Ipv4Addr::LOCALHOST, p)).err().map(|e| format!("{p}: {e}"))).collect();
            done.store(true, Ordering::Relaxed);
            failed
        });
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    #[should_panic(expected = "write_program")]
    fn a_missing_folder_is_a_clear_failure() {
        write_program("/nonexistent-kagent-folder/x", "#!/bin/sh\n");
    }
}
