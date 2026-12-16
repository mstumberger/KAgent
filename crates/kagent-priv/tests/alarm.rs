//! The helper's last stop (priv-ops.md section 9.1): `RealSystem::alarm` ends the process even when the parent left SIGALRM ignored
//! or blocked, since both are inherited across exec. The test runs itself again as a child that inherits an ignored or a blocked
//! signal (blocked before an `execv`, because Rust's `Command` resets the mask of a child it starts); the child must die of SIGALRM.
//! No root, no network.

use std::ffi::CString;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;
use std::time::{Duration, Instant};

use kagent_priv::system::{RealSystem, System};

const CHILD: &str = "KAGENT_PRIV_ALARM_CHILD";
const NAME: &str = "the_alarm_ends_the_process_even_when_the_signal_was_ignored_or_blocked";

fn args() -> [&'static str; 4] {
    ["--exact", NAME, "--test-threads=1", "--nocapture"]
}

/// Block SIGALRM in this thread and replace the process with the test binary again: the new process starts with it blocked.
fn exec_blocked() -> ! {
    let exe = CString::new(std::env::current_exe().unwrap().into_os_string().into_encoded_bytes()).unwrap();
    let mut argv: Vec<CString> = vec![exe.clone()];
    argv.extend(args().iter().map(|a| CString::new(*a).unwrap()));
    let mut envp: Vec<CString> = std::env::vars().filter(|(k, _)| k != CHILD).map(|(k, v)| CString::new(format!("{k}={v}")).unwrap()).collect();
    envp.push(CString::new(format!("{CHILD}=run")).unwrap());
    let argv_p: Vec<*const libc::c_char> = argv.iter().map(|a| a.as_ptr()).chain([std::ptr::null()]).collect();
    let envp_p: Vec<*const libc::c_char> = envp.iter().map(|a| a.as_ptr()).chain([std::ptr::null()]).collect();
    // SAFETY: the sigset is initialised by sigemptyset before use; argv and envp are NUL-terminated arrays of valid C strings that
    // outlive the call; execve only returns on failure.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGALRM);
        assert_eq!(libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()), 0);
        libc::execve(exe.as_ptr(), argv_p.as_ptr(), envp_p.as_ptr());
    }
    panic!("execve failed: {}", std::io::Error::last_os_error());
}

#[test]
fn the_alarm_ends_the_process_even_when_the_signal_was_ignored_or_blocked() {
    match std::env::var(CHILD).as_deref() {
        Ok("blocked") => exec_blocked(),
        Ok(how) => {
            if how == "ignored" {
                // SAFETY: setting a signal's disposition to SIG_IGN has no preconditions; the result is checked.
                assert_ne!(unsafe { libc::signal(libc::SIGALRM, libc::SIG_IGN) }, libc::SIG_ERR);
            }
            RealSystem.alarm(1);
            std::thread::sleep(Duration::from_secs(4));
            // Still alive: the alarm did not end it.
            std::process::exit(0);
        }
        Err(_) => {}
    }
    for how in ["ignored", "blocked"] {
        let start = Instant::now();
        let status = Command::new(std::env::current_exe().unwrap()).args(args()).env(CHILD, how).status().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGALRM), "{how}: the child must end by SIGALRM: {status:?}");
        assert!(start.elapsed() < Duration::from_secs(4), "{how}: it ended at the alarm");
    }
}
