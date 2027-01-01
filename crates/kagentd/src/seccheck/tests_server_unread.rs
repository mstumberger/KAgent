//! What was not read on a server is never clean (security-checks.md section 18.1 V4): missing programs, time limits, cut lists and
//! failed reads.

use super::checks::{self, Outcome, FINDINGS_MAX};
use super::server_rows::{self, Said};
use super::server_ssh::check_input;
use super::server_state;
use super::tests_server_rig::{proven, ran, rows, server_play};
use super::{server_files, server_net};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// The real script under `sh` with only these programs, each a stub; `timeout`, when given, is the status it ends with.
fn with_only(programs: &[&str], timeout: Option<i32>) -> server_rows::Rows {
    let dir = tempfile::Builder::new().prefix("kagent-s4-").tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(dir.path().join(".ssh")).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    for name in programs {
        kagent_core::testkit::write_program(bin.join(name), "#!/bin/sh\necho stub\n");
    }
    if let Some(status) = timeout {
        kagent_core::testkit::write_program(bin.join("timeout"), format!("#!/bin/sh\nexit {status}\n"));
    }
    // Only the stubs: a system folder behind them could hold the real programs.
    let input = String::from_utf8(check_input(TOKEN).unwrap()).unwrap().replace(":/usr/sbin:/sbin", "");
    let mut child = std::process::Command::new("/bin/sh")
        .env_clear()
        .env("PATH", &bin)
        .env("HOME", dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), input.as_bytes()).unwrap();
    server_rows::parse(&String::from_utf8_lossy(&child.wait_with_output().unwrap().stdout), TOKEN)
}

#[test]
fn missing_stat_or_find() {
    let no_stat = with_only(&["find"], None);
    for row in ["secrets", "envs", "nginx-keys", "sites", "logs"] {
        assert_eq!(no_stat.said(row), Said::NotChecked, "{row}");
    }
    let no_find = with_only(&["stat"], None);
    for row in ["envs", "nginx-keys"] {
        assert_eq!(no_find.said(row), Said::NotChecked, "{row}");
    }
    let note = server_files::files(&no_stat).report("web1").note.unwrap();
    assert!(note.contains("not checked (stat or find is not there): the modes of the secret files"), "{note}");
}

#[test]
fn timeout_143() {
    // The password file is on every Linux, so the row has a file to ask `stat` about, and the limit ends it.
    for status in [124, 143] {
        let cut = with_only(&["stat", "find"], Some(status));
        for row in ["secrets", "envs"] {
            assert_eq!(cut.said(row), Said::NotChecked, "{row} {status}");
        }
        let note = server_net::listen(&rows(&[("listen", status, "")])).report("web1").note.unwrap();
        assert!(note.contains("not checked (took too long): "), "{note}");
    }
    for (status, why) in [(1, "the read failed"), (100, "the read failed"), (77, "needs root")] {
        let note = server_net::listen(&rows(&[("listen", status, "")])).report("web1").note.unwrap();
        assert!(note.contains(&format!("not checked ({why}): ")), "{status}: {note}");
    }
}

#[test]
fn an_empty_secrets_row_and_no_sshd_config_are_not_checked() {
    let report = server_files::files(&rows(&[("secrets", 0, "")])).report("web1");
    assert!(report.note.unwrap().contains("not checked (nothing came back): the modes of the secret files"));
    let report = server_net::sshd(&rows(&[("sshd-t", 78, ""), ("sshd-files", 78, "")])).report("web1");
    assert!(matches!(report.outcome, Outcome::Failed(_)) && !report.unread.is_empty());
    assert!(report.note.unwrap().contains("not checked (no ssh server settings found)"));
}

fn open_envs(count: usize) -> String {
    (0..count).map(|i| format!("644 www 10 /var/www/a{i:03}/.env\n")).collect()
}

/// A finding that falls behind the cut of a list stays open: it was not looked at.
#[tokio::test]
async fn fifty_one_open_files() {
    let last = "644 www 10 /var/www/zz-last/.env";
    let (r, f, t) = proven(&[("envs", 0, last)]).await;
    let token = r.sec.store.proof(&t).unwrap().token;
    assert_eq!(ran(&r, &t, checks::SERVER_FILES).await, Outcome::Ran);
    let many = open_envs(50) + last;
    f.plays(&server_play(&token, &[("envs", 0, &many)]));
    assert_eq!(ran(&r, &t, checks::SERVER_FILES).await, Outcome::Ran);
    let findings = r.sec.store.findings(Some(&t.id), None, r.sec.now()).unwrap();
    assert_eq!(findings.len(), 51);
    assert!(findings.iter().all(|f| f.state == "open"), "{:?}", findings.iter().find(|f| f.state != "open"));
    assert!(r.sec.not_checked(|_| true).unwrap().join("\n").contains("not checked (too many to list)"));
}

#[test]
fn every_cut_of_a_list_says_so() {
    let cut = |report: super::checks::Report, what: &str| {
        let note = report.note.unwrap();
        assert!(!report.unread.is_empty() && note.contains(&format!("not checked (too many to list): {what}")), "{note}");
    };
    // The row itself ends a list at 200 lines, also when none of them is a finding.
    let closed: String = (0..200).map(|i| format!("600 www 10 /var/www/a{i}/.env\n")).collect();
    cut(server_files::files(&rows(&[("envs", 0, &closed)])).report("web1"), "the .env files");
    let disks: String = (0..51).map(|i| format!("/dev/sd{i} 100 99 1 99% /d{i}\n")).collect();
    cut(server_files::files(&rows(&[("disk", 0, &disks)])).report("web1"), "disk space");
    let units: String = (0..51).map(|i| format!("u{i}.service loaded failed failed x\n")).collect();
    cut(server_state::services(&rows(&[("units", 0, &units)])).report("web1"), "failed services");
    let containers: String = (0..51).map(|i| format!("c{i}\t0.0.0.0:5432->5432/tcp\n")).collect();
    cut(server_state::services(&rows(&[("docker", 0, &containers)])).report("web1"), "containers");
}

#[test]
fn more_findings_than_a_check_keeps_fail_it() {
    let sockets: String = (0..=FINDINGS_MAX).map(|i| format!("tcp LISTEN 0 1 0.0.0.0:{} 0.0.0.0:*\n", i + 1)).collect();
    let report = server_net::listen(&rows(&[("listen", 0, &sockets)])).report("web1");
    assert_eq!(report.outcome, Outcome::Failed(format!("too many findings: {}", FINDINGS_MAX + 1)));
    assert!(report.found.is_empty());
}

/// `find` that could not search a folder says so with its own status: what it did list is judged, and nothing of that row turns fixed.
#[tokio::test]
async fn a_folder_the_login_cannot_search_was_not_read() {
    for (row, line, what) in [("envs", "644 www 10 /var/www/shop/.env", "the .env files of web folders"), ("nginx-keys", "644 root 90 /etc/nginx/ssl/site.key", "the key files of nginx")] {
        let (r, f, t) = proven(&[(row, 0, line)]).await;
        let token = r.sec.store.proof(&t).unwrap().token;
        let open = |r: &super::test_rig::Rig| r.sec.store.findings(Some(&t.id), Some("open"), r.sec.now()).unwrap().len();
        assert_eq!(ran(&r, &t, "server-files").await, Outcome::Ran);
        assert_eq!(open(&r), 1, "{row}");
        f.plays(&server_play(&token, &[(row, 65, "")]));
        r.pass(1);
        assert_eq!(ran(&r, &t, "server-files").await, Outcome::Ran);
        assert_eq!(open(&r), 1, "{row}: an unsearched folder is not clean");
        let note = r.sec.store.last_note(&t.id, "server-files").unwrap().unwrap();
        assert!(note.contains(&format!("not checked (some folders could not be searched): {what}")), "{note}");
        f.plays(&server_play(&token, &[(row, 0, "")]));
        r.pass(1);
        assert_eq!(ran(&r, &t, "server-files").await, Outcome::Ran);
        assert_eq!(open(&r), 0, "{row}: a full answer without it fixes it");
        // What a partial search did list is still found.
        f.plays(&server_play(&token, &[(row, 65, line)]));
        r.pass(1);
        assert_eq!(ran(&r, &t, "server-files").await, Outcome::Ran);
        assert_eq!(open(&r), 1, "{row}");
    }
}
