//! The lock read against a fake `loginctl` (a program in a temp folder): the three properties in one process, the fall back to the
//! `Display` session, and the fail-closed answers.

use std::path::Path;
use std::time::Duration;

use kagent_core::testkit::write_program;

use super::lock::read;

fn gone(pid: u32) -> bool {
    for _ in 0..50 {
        if !Path::new(&format!("/proc/{pid}")).exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// A fake `loginctl`. `show-user` answers the Display session `c7`. `show-session <id>` prints `User=`, `Type=` and `LockedHint=` as the
/// systemd tool does (the order of the lines is not the order asked); `kind` is shell that says the type from `$2`, `hint` the lock.
fn fake(d: &Path, hint: &str, user: &str, kind: &str) {
    write_program(
        d.join("loginctl"),
        format!("#!/bin/sh\nd=$(dirname \"$0\")\necho \"$*\" >> \"$d/calls\"\ncase \"$1\" in\n  show-user) echo c7 ;;\n  show-session)\n    [ -f \"$d/gone-$2\" ] && exit 1\n    echo LockedHint={hint}; echo Type=$({kind}); echo User={user} ;;\nesac\n"),
    );
}

fn calls(d: &Path) -> Vec<String> {
    std::fs::read_to_string(d.join("calls")).unwrap_or_default().lines().map(String::from).collect()
}

fn mine() -> &'static str {
    "$(id -u)"
}

#[tokio::test]
async fn the_lock_state_is_read_from_loginctl_and_fails_closed() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("loginctl");
    for (hint, want) in [("yes", Some(true)), ("no", Some(false)), ("", None), ("maybe", None)] {
        fake(d.path(), hint, mine(), "echo x11");
        assert_eq!(read(&p, Some("c3")).await, want, "{hint}");
        assert_eq!(read(&p, None).await, want, "{hint}: with no session in the environment the user's Display session is asked");
    }
    assert_eq!(read(&d.path().join("missing"), Some("c3")).await, None, "no loginctl");
    fake(d.path(), "no", mine(), "echo x11");
    assert_eq!(read(&p, Some("bad id; rm")).await, Some(false), "a bad id in the environment is not used: the Display session is");
    write_program(&p, "#!/bin/sh\nexit 1\n");
    assert_eq!(read(&p, Some("c3")).await, None, "a loginctl that fails");
}

/// The session must be this user's and graphical; another user's, with no usable Display session either, is unknown (locked).
#[tokio::test]
async fn a_session_that_is_not_the_owners_or_not_graphical_is_an_unknown_lock() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("loginctl");
    for kind in ["tty", "unspecified", "web"] {
        fake(d.path(), "no", mine(), &format!("echo {kind}"));
        assert_eq!(read(&p, Some("c3")).await, None, "{kind}: the Display session is no better here");
    }
    fake(d.path(), "no", "0", "echo x11");
    assert_eq!(read(&p, Some("c3")).await, None, "another user's session");
    for kind in ["x11", "wayland", "mir"] {
        fake(d.path(), "no", mine(), &format!("echo {kind}"));
        assert_eq!(read(&p, Some("c3")).await, Some(false), "{kind}");
    }
}

/// S4 of the third review: an environment session that is a tty, or gone, falls back to the Display session; one process per
/// question (the three properties together).
#[tokio::test]
async fn a_tty_or_gone_session_in_the_environment_falls_back_to_the_display_session() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("loginctl");
    // c4 is a tty session; the Display session c7 is graphical and locked.
    fake(d.path(), "yes", mine(), "if [ \"$2\" = c4 ]; then echo tty; else echo wayland; fi");
    assert_eq!(read(&p, Some("c4")).await, Some(true), "the tty session is passed over for the Display session");
    assert_eq!(calls(d.path()), ["show-session c4 -p User -p Type -p LockedHint", format!("show-user {} -p Display --value", std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).unwrap()).as_str(), "show-session c7 -p User -p Type -p LockedHint"], "one process per question");
    // A graphical environment session is asked alone: one process.
    std::fs::remove_file(d.path().join("calls")).unwrap();
    assert_eq!(read(&p, Some("c7")).await, Some(true));
    assert_eq!(calls(d.path()), ["show-session c7 -p User -p Type -p LockedHint"]);
    // A session that is gone (the call fails) falls back too.
    std::fs::write(d.path().join("gone-c9"), "").unwrap();
    assert_eq!(read(&p, Some("c9")).await, Some(true));
}

#[tokio::test]
async fn a_loginctl_that_hangs_is_none_within_two_seconds_and_is_killed() {
    let d = tempfile::tempdir().unwrap();
    write_program(d.path().join("loginctl"), "#!/bin/sh\necho $$ > \"$(dirname \"$0\")/pid\"\nexec sleep 60\n");
    let t = std::time::Instant::now();
    assert_eq!(read(&d.path().join("loginctl"), Some("c3")).await, None);
    assert!(t.elapsed() < Duration::from_secs(4));
    let pid: u32 = std::fs::read_to_string(d.path().join("pid")).unwrap().trim().parse().unwrap();
    assert!(gone(pid), "the hanging loginctl was killed");
}
