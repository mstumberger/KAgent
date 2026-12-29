//! Test-only helpers shared by every crate's tests (feature `testkit`, always on under `cfg(test)`).
//! Nothing here is in the release binary.

use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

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
/// Never `bind("127.0.0.1:0")` for this: that port is given back, and the kernel hands it to the next program that asks for any
/// port, or to an outgoing connection, before the test's program has bound it ("Address already in use"; about 1 run in 130 of
/// `remote_door`, 2026-12-29). These ports lie below the range the kernel hands out (32768 and up on Linux) and below the ports of
/// `scripts/gate_suites.py` (20000 to 31999), each is given once per test process, and two processes start at different places.
pub fn spare_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    const FIRST: u32 = 10_000;
    const COUNT: u32 = 10_000;
    for _ in 0..COUNT {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = (FIRST + (std::process::id().wrapping_mul(64).wrapping_add(n)) % COUNT) as u16;
        if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok() {
            return port;
        }
    }
    panic!("spare_port: every port from {FIRST} on is taken");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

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
        assert!(ports.iter().all(|p| (10_000..20_000).contains(p) && *p < first), "{ports:?}, the kernel's start at {first}");
    }

    #[test]
    fn a_port_somebody_listens_on_is_passed_over() {
        let held: Vec<TcpListener> = (0..3).map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, spare_port())).unwrap()).collect();
        let taken: Vec<u16> = held.iter().map(|l| l.local_addr().unwrap().port()).collect();
        assert!(!taken.contains(&spare_port()));
    }

    #[test]
    #[should_panic(expected = "write_program")]
    fn a_missing_folder_is_a_clear_failure() {
        write_program("/nonexistent-kagent-folder/x", "#!/bin/sh\n");
    }
}
