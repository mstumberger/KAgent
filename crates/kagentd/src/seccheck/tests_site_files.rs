//! `public-files` against fake sites on this machine (security-checks.md section 17.5), and what is nowhere after all site checks.

use std::sync::Arc;

use super::checks::{Outcome, HEADERS, PUBLIC_FILES, TLS};
use super::site;
use super::site_files::{FILES, SECURITY_TXT};
use super::tests_code_runs::nowhere;
use super::tests_site_rig::{certs, env, https, ports, quick, reply, Answer, CertSpec, Got, HOST};
use super::tests_site_runs::lab;

/// The start of each file, as its program's documentation shows it (from documentation, not recorded).
const REAL: [(&str, &[u8]); 23] = [
    ("/.env", b"# app\nDATABASE_URL=postgres://x\n"),
    ("/.git/HEAD", b"ref: refs/heads/main\n"),
    ("/.git/config", b"[core]\n\trepositoryformatversion = 0\n"),
    ("/.svn/entries", b"12\n\ndir\n"),
    ("/.DS_Store", b"\0\0\0\x01Bud1\0\0\x10\0"),
    ("/backup.zip", b"PK\x03\x04\x14\0"),
    ("/backup.sql", b"-- MySQL dump 10.13\n"),
    ("/dump.sql", b"CREATE TABLE users (id int);\n"),
    ("/db.sqlite3", b"SQLite format 3\0\x10\0"),
    ("/config.php.bak", b"<?php\n$db = 'x';\n"),
    ("/wp-config.php.bak", b"<?php\ndefine('DB_NAME', 'x');\n"),
    ("/.htpasswd", b"admin:$apr1$abc$def\n"),
    ("/server-status", b"<html><h1>Apache Server Status for x</h1>"),
    ("/server-info", b"<html><h1>Apache Server Information</h1>"),
    ("/phpinfo.php", b"<html><title>phpinfo()</title>PHP Version 8.3"),
    ("/actuator/env", b"{\"activeProfiles\":[],\"propertySources\":[]}"),
    ("/actuator", b"{\"_links\":{\"heapdump\":{\"href\":\"x\"}}}"),
    ("/.aws/credentials", b"[default]\naws_access_key_id = X\n"),
    ("/id_rsa", b"-----BEGIN OPENSSH PRIVATE KEY-----\n"),
    ("/docker-compose.yml", b"version: '3'\nservices:\n  web:\n"),
    ("/.npmrc", b"//registry.npmjs.org/:_authToken=x\n"),
    ("/composer.lock", b"{\n \"_readme\": [],\n \"content-hash\": \"x\"\n}"),
    ("/metrics", b"# HELP up x\n# TYPE up gauge\nup 1\n"),
];

/// A catch-all page that holds words some markers look for.
const PAGE: &[u8] = b"<!doctype html>\n<html><body>services:\nCREATE TABLE x\nNAME=1\n[core]\nref: refs/heads/main\n</body></html>";

#[test]
fn each_marker_takes_its_file_and_not_a_page() {
    assert_eq!(FILES.map(|f| f.path), REAL.map(|r| r.0));
    for (row, (path, start)) in FILES.iter().zip(REAL) {
        assert!((row.marker)(start), "{path}");
        assert!(!(row.marker)(PAGE), "{path} takes a page");
        assert!(!(row.marker)(b"") && !(row.marker)(b"Not Found\n"), "{path}");
    }
}

/// R7: the table is short, fixed and plain: no query, no traversal, no attack string.
#[test]
fn the_table_holds_plain_paths_only() {
    let paths: Vec<&str> = FILES.iter().map(|f| f.path).chain([SECURITY_TXT]).collect();
    assert_eq!(paths.len(), 24);
    for p in paths {
        assert!(p.starts_with('/') && !p.contains("..") && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b)), "{p}");
    }
}

pub async fn files(answer: Answer) -> (super::checks::Report, Vec<Got>) {
    let c = certs(&CertSpec::default());
    let s = https(&c, answer).await;
    let report = site::run(PUBLIC_FILES, HOST, &env(&Arc::default(), s.port, 1, &c, quick(), chrono::Utc::now().timestamp())).await;
    (report, s.requests())
}

#[tokio::test]
async fn a_site_that_answers_200_to_everything_gives_nothing() {
    let _ports = ports().await;
    for body in [PAGE, b"<html>phpinfo() PHP Version Apache Server Status \"heapdump\"</html>" as &[u8], b"OK\nservices:\nCREATE TABLE a\nDB_HOST=1\n"] {
        let (r, asked) = files(Arc::new(move |_| reply(200, &[], body))).await;
        assert_eq!((r.outcome.clone(), r.found.len(), asked.len()), (Outcome::Ran, 0, 25), "{:?}", r.found);
    }
}

#[tokio::test]
async fn a_real_file_is_found_and_only_fixed_paths_are_asked() {
    let _ports = ports().await;
    let (r, asked) = files(Arc::new(|g| match g.path.as_str() {
        "/.git/HEAD" => reply(200, &[], b"ref: refs/heads/main\n"),
        SECURITY_TXT => reply(200, &[], b""),
        _ => reply(404, &[], b"Not Found"),
    }))
    .await;
    assert_eq!(r.outcome, Outcome::Ran);
    assert_eq!(r.found.iter().map(|f| (f.severity, f.place.as_str())).collect::<Vec<_>>(), [("high", "shop.example: /.git/HEAD")]);
    assert!(asked[0].path.starts_with("/kagent-check-"));
    let table: Vec<&str> = FILES.iter().map(|f| f.path).chain([SECURITY_TXT]).collect();
    assert_eq!(asked[1..].iter().map(|g| g.path.as_str()).collect::<Vec<_>>(), table);
    assert_eq!(asked.iter().map(|g| g.method.as_str()).filter(|m| *m != "GET").collect::<Vec<_>>(), ["HEAD"]);
}

#[tokio::test]
async fn every_file_at_once_and_no_security_txt() {
    let _ports = ports().await;
    let (r, _) = files(Arc::new(|g| match REAL.iter().find(|r| r.0 == g.path) {
        Some(found) => reply(200, &[], found.1),
        None => reply(404, &[], b"Not Found"),
    }))
    .await;
    assert_eq!((r.outcome.clone(), r.found.len()), (Outcome::Ran, 24));
    assert_eq!(r.found[23].severity, "info");
}

/// R3: what could not be judged is not clean.
#[tokio::test]
async fn a_server_error_or_pushback_is_not_clean() {
    let _ports = ports().await;
    let (r, _) = files(Arc::new(|g| if g.path == "/.env" { reply(503, &[], b"") } else { reply(404, &[], b"") })).await;
    assert!(matches!(&r.outcome, Outcome::Failed(w) if w.starts_with("1 paths were not judged")), "{:?}", r.outcome);
    let (r, asked) = files(Arc::new(|_| reply(403, &[], b""))).await;
    assert!(matches!(&r.outcome, Outcome::Failed(w) if w.contains("pushed back")), "{:?}", r.outcome);
    assert_eq!(asked.len(), 20);
}

/// R4: a planted body marker and a planted cookie value are in no file, record or answer.
#[tokio::test]
async fn no_body_and_no_cookie_value_is_kept() {
    let _ports = ports().await;
    // No piece of six characters of these is a word KAgent writes itself (`holds_a_part` looks for such pieces).
    let body = format!("{}{}", "Qz7kXv9J", "w2RtY4mP8d53");
    let cookie = format!("{}{}", "Hn3bTq6L", "s5VgZ1xK9c29");
    let (env_file, set, page) = (format!("SECRET_NAME={body}\n"), format!("set-cookie: sid={cookie}"), format!("<html>{body}</html>"));
    let lab = lab(Arc::new(move |g| match g.path.as_str() {
        "/.env" => reply(200, &[&set], env_file.as_bytes()),
        _ => reply(200, &[&set], page.as_bytes()),
    }))
    .await;
    let target = lab.proven().await;
    for check in [TLS, HEADERS, PUBLIC_FILES] {
        assert_eq!(lab.run(&target, check).await, Outcome::Ran, "{check}");
    }
    let found = lab.sec.store.findings(Some(&target.id), Some("open"), lab.sec.now()).unwrap();
    assert!(found.iter().any(|f| f.check == PUBLIC_FILES) && found.iter().any(|f| f.check == HEADERS && f.title.contains("cookie")), "{found:?}");
    let said = [lab.sec.report_text(Some(&target.id), |_| true).unwrap(), lab.sec.report_text(None, |_| false).unwrap(), lab.sec.list_text(|_| true).unwrap()];
    assert!(said[0].contains(super::report::FENCE) && said[0].contains("/.env"), "{}", said[0]);
    nowhere(&lab.r, &target.id, &[body, cookie], &said).await;
}

/// Section 17.5: no row makes the application work. The heap dump is never asked for; the list of endpoints says it is public.
#[tokio::test]
async fn a_heap_dump_is_never_asked_for() {
    let _ports = ports().await;
    let (r, asked) = files(Arc::new(|g| match g.path.as_str() {
        SECURITY_TXT => reply(200, &[], b""),
        "/actuator" => reply(200, &[], br#"{"_links":{"self":{"href":"x"},"heapdump":{"href":"x/heapdump","templated":false}}}"#),
        _ => reply(404, &[], b""),
    }))
    .await;
    assert!(!asked.iter().any(|g| g.path == "/actuator/heapdump" || g.path == "/debug"), "{:?}", asked.iter().map(|g| &g.path).collect::<Vec<_>>());
    assert_eq!(r.found.iter().map(|f| (f.severity, f.title, f.place.as_str())).collect::<Vec<_>>(), [("high", "The heap dump endpoint is listed as public", "shop.example: /actuator")]);
}
