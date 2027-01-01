//! What a look at this PC opens and how much of it (security-checks.md section 19.7 H2 and H4): a certificate path is looked at before
//! it is opened, the files read are capped, and the daemon's own user's processes come first.

use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::json;

use super::host_read::{regular, PROCS_MAX};
use super::signs_rules::HOST_MORE;
use super::tests_host_pass::{certificates, desk, file, Desk};
use crate::watch::Severity;

fn report(d: &Desk) -> serde_json::Value {
    json!(d.r.sec.host_report().unwrap())
}

/// Opening a pipe to read it lets a waiting writer go on, as opening a device can start something: only the name is looked at first.
#[test]
fn a_pipe_named_as_a_certificate_is_not_opened() {
    let d = desk();
    let pipe = d.fake.dir.path().join("ca.pem");
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let (opened, waiting) = channel();
    let writer = {
        let pipe = pipe.clone();
        std::thread::spawn(move || {
            let file = std::fs::OpenOptions::new().write(true).open(pipe);
            let _ = opened.send(file.is_ok());
        })
    };
    // The writer has to be waiting before the look.
    std::thread::sleep(Duration::from_millis(100));
    d.fake.process(10, "node", &[("SSL_CERT_FILE", pipe.to_str().unwrap())]);
    d.pc.pass();
    let woken = waiting.recv_timeout(Duration::from_millis(300)).is_ok();
    // Let the writer go and join it, whatever was found.
    let reader = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(&pipe).unwrap();
    writer.join().unwrap();
    drop(reader);
    assert!(!woken, "the look opened the pipe");
    assert!(d.raised().is_empty());
}

#[test]
fn at_most_64_certificate_files_are_read_and_the_rest_is_said() {
    let d = desk();
    for pid in 1..=65 {
        let path = file(&d.fake, &format!("ca{pid}.pem"), &certificates(1));
        d.fake.process(pid, "node", &[("SSL_CERT_FILE", &path)]);
    }
    // Names of no file take no place.
    d.fake.process(0, "node", &[("SSL_CERT_FILE", "/nowhere/a"), ("CURL_CA_BUNDLE", "/nowhere/b")]);
    d.pc.pass();
    let said = report(&d);
    assert_eq!((said["found"].as_u64(), said["certsSkipped"].as_u64()), (Some(64), Some(1)), "{said}");
}

#[test]
fn processes_of_the_daemons_user_come_first_and_the_left_out_are_said() {
    let d = desk();
    let last = PROCS_MAX as u32 + 1000;
    for pid in 1..=PROCS_MAX as u32 {
        let folder = d.fake.proc().join(pid.to_string());
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("comm"), "x\n").unwrap();
    }
    d.pc.root().as_other(1..=PROCS_MAX as u32);
    let one = file(&d.fake, "ca.pem", &certificates(1));
    d.fake.process(last, "node", &[("SSL_CERT_FILE", &one)]);
    d.pc.pass();
    assert_eq!(report(&d)["beyond"], 1);
    let raised = d.raised();
    let left_out = raised.iter().find(|a| a.rule == HOST_MORE).unwrap();
    assert_eq!((left_out.severity, left_out.dedupe_key.as_str()), (Severity::Info, "signs-more:this-pc:processes"));
    assert_eq!(left_out.evidence[0]["text"], "processes left out: 1");
    assert!(raised.iter().any(|a| a.evidence[0]["text"].as_str().unwrap().contains("'node'")), "our own process was left out");
}

/// No test opens a real device: the type decides, and it is asked of modes.
#[test]
fn only_a_regular_file_is_read() {
    assert!(regular(libc::S_IFREG | 0o644));
    for other in [libc::S_IFCHR, libc::S_IFBLK, libc::S_IFIFO, libc::S_IFSOCK, libc::S_IFLNK, libc::S_IFDIR] {
        assert!(!regular(other | 0o666), "{other:o}");
    }
}
