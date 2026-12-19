//! Test-only helpers shared by every crate's tests (feature `testkit`, always on under `cfg(test)`).
//! Nothing here is in the release binary.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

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
    #[should_panic(expected = "write_program")]
    fn a_missing_folder_is_a_clear_failure() {
        write_program("/nonexistent-kagent-folder/x", "#!/bin/sh\n");
    }
}
