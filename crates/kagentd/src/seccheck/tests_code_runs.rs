//! `secrets` through a whole run (security-checks.md section 16.6): a made-up secret is found and its value is then nowhere; a hostile
//! repository runs nothing and shows nothing from outside; a limit, a missing sandbox and Stop never read as clean.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::sandbox::Probe;
use kagent_core::testkit::write_program;
use serde_json::json;

use super::checks::{self, Outcome, Report, Resolved, Tools, FINDINGS_MAX};
use super::code::{CodeEnv, Limits, SandboxProbe, NO_SANDBOX};
use super::settings::{Kind, Target};
use super::test_rig::{rig, sandbox, Rig};
use super::tests_code::{password, token};
use super::tests_runs::run;
use super::tests_tool::desk;

pub fn git(dir: &Path, sub: &str, args: &[&str]) {
    let out = super::git::command(dir, sub, args).unwrap().env("GIT_AUTHOR_NAME", "a").env("GIT_AUTHOR_EMAIL", "a@b").env("GIT_COMMITTER_NAME", "a").env("GIT_COMMITTER_EMAIL", "a@b").output().unwrap();
    assert!(out.status.success(), "git {sub}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A repository in the rig's home that tracks `files`, registered.
pub fn planted(r: &Rig, name: &str, files: &[(&str, &str)]) -> Target {
    let dir = r.home.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, "init", &["-q"]);
    for (file, content) in files {
        put(&dir, file, content);
    }
    r.sec.add_target(Kind::Repo, dir.to_str().unwrap(), None).unwrap()
}

pub fn put(dir: &Path, file: &str, content: &str) {
    std::fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
    std::fs::write(dir.join(file), content).unwrap();
    git(dir, "add", &["-f", "--", file]);
}

/// Every file under `dir`, but for the folder `but`.
fn files_under(dir: &Path, but: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() && p != but => files_under(&p, but, out),
            Ok(t) if t.is_file() => out.push(p),
            _ => {}
        }
    }
}

/// Whether `bytes` hold a piece of six characters of one of `values` (or a shorter value whole).
pub fn holds_a_part(bytes: &[u8], values: &[String]) -> bool {
    let pieces: std::collections::HashSet<&[u8]> = values.iter().flat_map(|v| v.as_bytes().windows(v.len().min(6))).collect();
    (1..=6).any(|n| pieces.iter().any(|p| p.len() == n) && bytes.windows(n).any(|w| pieces.contains(w)))
}

/// No part of the values is in any file KAgent wrote (the store, the evidence, the conversations), audit record, route answer or one of
/// `said`. A failure names where, never the value.
pub async fn nowhere(r: &Rig, target: &str, values: &[String], said: &[String]) {
    let mut held: Vec<(String, Vec<u8>)> = said.iter().enumerate().map(|(i, s)| (format!("answer {i}"), s.clone().into_bytes())).collect();
    let mut files = Vec::new();
    files_under(r.dir.path(), &r.home, &mut files);
    assert!(files.iter().any(|f| f.ends_with("seccheck.sqlite")) && files.iter().any(|f| f.to_string_lossy().contains("evidence")), "the store and the evidence are among them");
    held.extend(files.iter().map(|f| (f.display().to_string(), std::fs::read(f).unwrap_or_default())));
    held.push(("the audit records".into(), serde_json::to_vec(&*r.records.kept.lock().unwrap()).unwrap()));
    let found = r.sec.store.findings(Some(target), None, r.sec.now()).unwrap();
    let mut routes = vec!["/seccheck".to_string(), "/seccheck/findings".into(), format!("/seccheck/runs/{}", r.sec.store.last_run(target).unwrap().unwrap().id)];
    routes.extend(found.iter().flat_map(|f| f.evidence.iter().map(move |e| format!("/seccheck/findings/{}/evidence/{}", f.id, e.sha256))));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let app = super::http::routes::<()>(r.sec.clone());
    let served = tokio::spawn(async move { axum::serve(listener, app).await });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for route in routes {
        let answer = client.get(format!("http://{at}{route}")).send().await.unwrap();
        assert!(answer.status().is_success(), "{route}");
        held.push((route, answer.bytes().await.unwrap().to_vec()));
    }
    served.abort();
    for (what, bytes) in held {
        assert!(!holds_a_part(&bytes, values), "a part of a secret's value is in {what}");
    }
}

fn config() -> String {
    format!("DB_PASSWORD = \"{}\"\nGITHUB = '{}'\n", password(), token())
}

#[tokio::test]
async fn a_planted_secret_is_found_and_its_value_is_nowhere() {
    for local in [true, false] {
        let d = desk(local).await;
        let t = planted(&d.r, "work", &[("src/config.py", &config()), ("tests/fixture.py", &format!("token = \"{}\"\n", password()))]);
        let (cards, _, ran) = d.chat(json!({"action": "run", "target": t.id, "check": "secrets"})).await;
        assert_eq!(cards.len(), 1);
        let (_, _, report) = d.chat(json!({"action": "report"})).await;
        let found = d.r.sec.store.findings(Some(&t.id), None, d.r.sec.now()).unwrap();
        let shape: Vec<(&str, bool)> = found.iter().map(|f| (f.severity.as_str(), f.place.starts_with("src/config.py:"))).collect();
        assert_eq!(shape, [("high", true), ("high", true), ("low", false)]);
        assert!(found.iter().any(|f| f.place.starts_with("src/config.py:2 [GitHub token #")), "{:?}", found.iter().map(|f| &f.place).collect::<Vec<_>>());
        // The same value in two files shows as the same one.
        let print = |p: &str| found.iter().find(|f| f.place.starts_with(p) && f.place.contains("named value")).unwrap().place.rsplit('#').next().unwrap().to_string();
        assert_eq!(print("src/config.py:1"), print("tests/fixture.py:1"));
        // Each piece keeps its marker: the redaction of the evidence store must not eat it.
        for f in &found {
            let (_, text) = d.r.sec.store.evidence(&f.id, &f.evidence[0].sha256).unwrap();
            let kind = f.place.split(['[', '#']).nth(1).unwrap().trim();
            assert!(text.contains(&format!("[secret: {kind}]")), "{text}");
        }
        assert_eq!(report.contains("src/config.py"), local, "{report}");
        nowhere(&d.r, &t.id, &[password(), token()], &[ran, report]).await;
    }
}

#[tokio::test]
async fn the_fingerprint_is_the_same_in_two_runs_and_another_for_another_key() {
    let places = |r: &Rig| r.sec.store.findings(None, None, r.sec.now()).unwrap().into_iter().map(|f| f.place).collect::<Vec<_>>();
    let mut seen = Vec::new();
    for _ in 0..2 {
        let r = rig();
        let t = planted(&r, "work", &[("a.py", &config())]);
        run(&r, &t.id, "secrets").await.unwrap();
        let first = places(&r);
        run(&r, &t.id, "secrets").await.unwrap();
        assert!(first.len() == 2 && first == places(&r), "{first:?}");
        seen.push(first);
    }
    assert_ne!(seen[0], seen[1]);
}

/// The check run by hand, with its own limits or sandbox.
pub async fn direct(r: &Rig, t: &Target, check: &str, change: impl FnOnce(&mut CodeEnv)) -> Report {
    let mut code = r.sec.code_env();
    change(&mut code);
    let tools = Tools { resolver: r.net.clone(), fetcher: r.net.clone(), code, ssh: super::server_ssh::Ssh::none(), now: 0 };
    checks::run(checks::check(check).unwrap(), &Resolved::Repo(PathBuf::from(&t.value)), &tools).await
}

pub struct NoSandbox;

#[async_trait]
impl SandboxProbe for NoSandbox {
    async fn probe(&self) -> Probe {
        Probe { mechanism: None, scope: false, tried: Vec::new(), missing: Some("none".into()) }
    }
}

#[tokio::test]
async fn a_hostile_repository_runs_no_program_and_shows_nothing_from_outside() {
    let r = rig();
    assert!(sandbox().probe().await.mechanism.is_some(), "this test needs bubblewrap");
    let outside = r.dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("away.py"), config()).unwrap();
    let name = "a\nb\u{1b}[31m.py";
    let t = planted(&r, "work", &[(name, &config()), ("big.bin", "x\n"), ("linked/away.py", "nothing\n")]);
    let dir = PathBuf::from(&t.value);
    std::os::unix::fs::symlink("/etc/passwd", dir.join("passwd")).unwrap();
    std::os::unix::fs::symlink(outside.join("away.py"), dir.join("home")).unwrap();
    let marker = r.dir.path().join("ran");
    let program = r.dir.path().join("marker");
    write_program(&program, format!("#!/bin/sh\ntouch '{}'\n", marker.display()));
    let p = program.display().to_string();
    put(&dir, ".gitattributes", "*.py diff=x filter=x\n");
    git(&dir, "add", &["-f", "--", "passwd", "home"]);
    for key in ["core.pager", "core.fsmonitor", "diff.external", "diff.x.textconv", "filter.x.clean", "filter.x.smudge", "filter.x.process"] {
        git(&dir, "config", &[key, &p]);
    }
    // A sparse file of 2 GiB where the index holds two bytes, and a folder swapped for a link that leads out.
    std::fs::File::create(dir.join("big.bin")).unwrap().set_len(2 << 30).unwrap();
    std::fs::remove_dir_all(dir.join("linked")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("linked")).unwrap();
    let report = direct(&r, &t, "secrets", |_| {}).await;
    assert_eq!(report.outcome, Outcome::Ran);
    assert!(report.found.iter().all(|f| f.place.starts_with("a b [31m.py:")) && report.found.len() == 2, "only the repository's own file: {}", report.found.len());
    let note = report.note.unwrap();
    assert!(note.contains("1 over 1 MiB") && note.contains("3 not regular files"), "{note}");
    assert_eq!(run(&r, &t.id, "secrets").await.unwrap(), Outcome::Ran);
    let stored = r.sec.store.findings(None, None, r.sec.now()).unwrap();
    assert!(stored.iter().all(|f| !f.place.contains(['\n', '\u{1b}'])), "the name is one clean line");
    assert!(!marker.exists(), "no program of the repository ran");
}

#[tokio::test]
async fn a_limit_and_a_missing_sandbox_never_read_as_clean_and_fix_nothing() {
    let r = rig();
    let t = planted(&r, "work", &[("a.py", &config()), ("b.py", "x = 1\n")]);
    run(&r, &t.id, "secrets").await.unwrap();
    let limited = direct(&r, &t, "secrets", |c| c.limits = Limits { files: 1, ..c.limits }).await;
    assert_eq!(limited.outcome, Outcome::Failed("too many files".into()));
    let skipped = direct(&r, &t, "secrets", |c| c.sandbox = Arc::new(NoSandbox)).await;
    assert_eq!(skipped.outcome, Outcome::Skipped(NO_SANDBOX.into()));
    for report in [limited, skipped] {
        r.sec.store.apply(&t.id, "secrets", &report, r.sec.now()).unwrap();
    }
    assert_eq!(r.sec.store.findings(None, Some("open"), r.sec.now()).unwrap().len(), 2);
    let many: String = (0..=FINDINGS_MAX).map(|i| format!("token_{i}x = \"Wq7!mZ9#pL4vR8{i:05}\"\n")).collect();
    put(Path::new(&t.value), "c.py", &many);
    assert!(matches!(run(&r, &t.id, "secrets").await.unwrap(), Outcome::Failed(why) if why.starts_with("too many findings")));
}

#[tokio::test]
async fn not_checked_names_each_check_that_did_not_run_and_no_longer_the_code() {
    let r = rig();
    let t = planted(&r, "work", &[("a.py", "x = 1\n")]);
    run(&r, &t.id, "secrets").await.unwrap();
    let index = Path::new(&t.value).join(".git/index");
    std::fs::write(&index, "broken").unwrap();
    run(&r, &t.id, "files").await.unwrap();
    std::fs::remove_file(&index).unwrap();
    git(Path::new(&t.value), "add", &["--", "a.py"]);
    run(&r, &t.id, "inventory").await.unwrap();
    let lines = r.sec.not_checked(|_| true).unwrap().join("\n");
    assert!(lines.contains("\"Unsafe files and settings\" failed") && lines.contains("\"Leaked secrets in the history\" has not run"), "{lines}");
    assert!(!lines.contains("\"Leaked secrets in the files\"") && lines.ends_with("Not built yet: checks of packages; for websites, DNS records and TLS versions older than 1.2."), "{lines}");
}

#[tokio::test]
async fn stop_ends_a_code_check() {
    let r = rig();
    let t = planted(&r, "work", &[("a.py", "x = 1\n")]);
    let index = Path::new(&t.value).join(".git/index");
    std::fs::remove_file(&index).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&index).status().unwrap().success());
    let started = r.sec.start(&t.id, "secrets", "owner").await.unwrap();
    r.sec.stop(&started.run_id).unwrap();
    assert_eq!(started.done.await.unwrap().outcome, Outcome::Skipped("stopped".into()));
}
