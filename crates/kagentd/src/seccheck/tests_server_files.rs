//! `server-files` and `server-logs`: each rule with a sample it must find and one it must not, and a planted value that goes nowhere.
//! The samples are written from the programs' documentation, not recorded.

use std::path::Path;

use super::checks::{self, Outcome};
use super::server_files::{self, days_since, file, full_disks, journal_size, kind_of, open_file, short_history, Secret};
use super::settings::Kind;
use super::tests_server_rig::{proven, ran, rows};

fn judged(row: &str, line: &str) -> Option<&'static str> {
    let f = file(line)?;
    open_file("secrets", kind_of(row, &f.path)?, &f).map(|h| h.severity)
}

#[test]
fn a_secret_file_open_to_others_is_found() {
    // Debian, Fedora and Arch modes, from documentation, not recorded.
    for fine in ["640 root 1203 /etc/shadow", "0 root 1203 /etc/shadow", "600 root 411 /etc/ssh/ssh_host_ed25519_key", "640 root 411 /etc/ssh/ssh_host_rsa_key", "644 deploy 90 /home/deploy/.ssh/authorized_keys"] {
        assert_eq!(judged("secrets", fine), None, "{fine}");
    }
    assert_eq!(judged("secrets", "644 root 1203 /etc/shadow"), Some("high"));
    assert_eq!(judged("secrets", "660 root 411 /etc/ssh/ssh_host_rsa_key"), Some("high"));
    assert_eq!(judged("secrets", "664 deploy 90 /home/deploy/.ssh/authorized_keys"), Some("high"));
    assert_eq!(judged("secrets", "604 deploy 90 /home/deploy/.ssh/id_ed25519"), Some("high"));
    assert_eq!(judged("nginx-keys", "644 root 90 /etc/nginx/ssl/site.key"), Some("high"));
    assert_eq!(judged("envs", "644 www 90 /var/www/shop/.env"), Some("medium"));
    assert_eq!(judged("envs", "600 www 90 /var/www/shop/.env"), None);
    assert_eq!(judged("sites", "646 root 90 /etc/nginx/conf.d/a.conf"), Some("medium"));
    assert_eq!(judged("sites", "644 root 90 /etc/nginx/conf.d/a.conf"), None);
}

#[test]
fn only_the_fixed_places_are_kept() {
    for (row, path) in [("secrets", "/etc/passwd"), ("secrets", "/home/a/.ssh/id_rsa.pub"), ("envs", "/home/a/.env"), ("envs", "/srv/a/.env password"), ("nginx-keys", "/srv/x.key")] {
        assert_eq!(kind_of(row, path), None, "{row} {path}");
    }
    assert_eq!(kind_of("secrets", "/root/.ssh/id_rsa"), Some(Secret::Key));
    assert_eq!(file("999 root 1 /x"), None);
    assert_eq!(file("644 root many /x"), None);
}

#[test]
fn a_disk_over_ninety_percent() {
    // From documentation, not recorded.
    let text = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n/dev/sda1         41152736  38000000   1000000      96% /\n/dev/sda2         41152736  36000000   5000000      90% /data\n/dev/loop3           65536     65536         0     100% /snap/core/1\ntmpfs              1000000    999999         1     100% /run";
    assert_eq!(full_disks(text).iter().map(|h| h.key.as_str()).collect::<Vec<_>>(), ["/"]);
}

#[test]
fn how_far_the_logs_reach() {
    let now = 1_800_000_000;
    let date = |days: i64| chrono::DateTime::from_timestamp(now - days * 86_400, 0).unwrap().format("%Y-%m-%d").to_string();
    assert_eq!(days_since(&date(40), now).map(|d| d >= 40), Some(true));
    assert_eq!(days_since("Failed password for root", now), None);
    assert!(short_history("logs-web", "x", 29).is_some() && short_history("logs-web", "x", 30).is_none());
    // Ubuntu, from documentation, not recorded.
    assert_eq!(journal_size("Archived and active journals take up 56.0M in the file system."), Some("56.0M"));
    assert_eq!(journal_size("take up secret in the file system"), None);
    let at = |days: i64| now - days * 86_400;
    let answer = |logs: String, journal: (i32, String)| server_files::logs(&rows(&[("journal-first", journal.0, &journal.1), ("logs", 0, &logs)]), now).report("web1");
    let short = answer(format!("10 {} /var/log/auth.log\n10 {} /var/log/auth.log.1\n10 {} /var/log/nginx/access.log\n10 {} /var/log/nginx/access.log.2.gz", at(0), at(7), at(0), at(14)), (0, String::new()));
    assert_eq!(short.found.len(), 2);
    let long = answer(format!("10 {} /var/log/secure\n10 {} /var/log/secure-1", at(0), at(7)), (0, date(90)));
    assert!(long.found.is_empty());
    // One file and a journal the login cannot read: not told, so not clean.
    let unknown = answer(format!("10 {} /var/log/auth.log", at(0)), (0, String::new()));
    assert!(unknown.found.is_empty() && unknown.note.unwrap().contains("not checked"));
    assert_eq!(answer(String::new(), (78, String::new())).found[0].title, "No login log is kept");
}

/// Every byte of the store's folder.
fn kept(dir: &Path, out: &mut String) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            kept(&path, out);
        } else {
            out.push_str(&String::from_utf8_lossy(&std::fs::read(path).unwrap()));
        }
    }
}

/// V5: a value planted in a command line, in a log line, in a file's content and in what surrounds the fields is in nothing KAgent
/// keeps or answers; control and bidirectional characters arrive cleaned.
#[tokio::test]
async fn a_planted_value_is_nowhere_and_hidden_characters_are_cleaned() {
    let planted = ["pl4nted", "-value-", "Zq8"].concat();
    let ss = format!("tcp LISTEN 0 1 0.0.0.0:5432 0.0.0.0:* users:((\"postgres -c password={planted}\",pid=1,fd=2))");
    let sshd = format!("passwordauthentication yes\nbanner {planted}\nciphers {planted},3des-cbc");
    let apt = format!("Inst {planted} [1] (2 Ubuntu:22.04/jammy-security [amd64])");
    let units = format!("web.service loaded failed failed {planted}");
    let docker = format!("db\t0.0.0.0:5432->5432/tcp\nx {planted}\t9/tcp");
    let secrets = format!("644 root 10 /etc/shadow\nroot:$6${planted}:19000:0:99999\n600 root 10 /etc/shadow {planted}");
    let envs = format!("644 www 10 /var/www/a\u{202e}b\u{7}/.env\nPASSWORD={planted}");
    let journal = format!("Failed password {planted} from 1.2.3.4");
    let given = [
        ("listen", 0, ss.as_str()), ("sshd-t", 0, sshd.as_str()), ("apt", 0, apt.as_str()), ("units", 0, units.as_str()), ("docker", 0, docker.as_str()),
        ("secrets", 0, secrets.as_str()), ("envs", 0, envs.as_str()), ("key-count", 0, planted.as_str()), ("journal-size", 0, journal.as_str()),
        ("journal-first", 0, journal.as_str()), ("logs", 0, journal.as_str()), ("reboot", 0, journal.as_str()), ("ufw", 0, journal.as_str()),
    ];
    let (r, _f, t) = proven(&given).await;
    for check in checks::CHECKS.iter().filter(|c| c.kinds.contains(&Kind::Server) && c.id != checks::PROOF) {
        assert_eq!(ran(&r, &t, check.id).await, Outcome::Ran, "{}", check.id);
    }
    let findings = r.sec.store.findings(None, None, r.sec.now()).unwrap();
    assert!(findings.len() >= 5);
    let mut said = serde_json::to_string(&findings).unwrap();
    for f in &findings {
        for e in &f.evidence {
            said.push_str(&r.sec.store.evidence(&f.id, &e.sha256).unwrap().1);
        }
    }
    said.push_str(&serde_json::to_string(&r.sec.store.assets(None).unwrap()).unwrap());
    said.push_str(&serde_json::to_string(&r.sec.store.last_run(&t.id).unwrap()).unwrap());
    said.push_str(&serde_json::to_string(&*r.records.kept.lock().unwrap()).unwrap());
    said.push_str(&r.sec.not_checked(|_| true).unwrap().join("\n"));
    said.push_str(&r.sec.report_text(None, |_| true).unwrap());
    kept(&r.sec.store.dir, &mut said);
    assert!(!said.contains(&planted), "the planted value was kept");
    assert!(findings.iter().any(|f| f.place.starts_with("/var/www/a")));
    assert!(findings.iter().all(|f| !f.place.chars().any(|c| c.is_control() || c == '\u{202e}')));
}
