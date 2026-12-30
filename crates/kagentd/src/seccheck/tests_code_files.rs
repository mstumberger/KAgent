//! `files` (security-checks.md sections 16.4 and 16.6): each rule finds its positive fixture and not its negative one.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::checks::Outcome;
use super::code::NO_SANDBOX;
use super::code_files::*;
use super::test_rig::rig;
use super::tests_code_runs::{direct, planted, NoSandbox};
use super::tests_runs::run;

type Cases = (fn(&str, &str) -> Option<usize>, &'static [(&'static str, &'static str)], &'static [(&'static str, &'static str)]);

const CASES: [Cases; 8] = [
    (conflict_markers, &[(".gitignore", "a\n<<<<<<< HEAD\nb\n")], &[(".gitignore", "# <<<<<<< not one\ntarget/\n"), ("notes.txt", "<<<<<<< HEAD\n")]),
    (
        unpinned_image,
        &[("Dockerfile", "FROM rust\n"), ("Dockerfile", "FROM --platform=linux/amd64 debian:latest AS a\n"), ("docker-compose.yml", "  image: nginx\n"), ("compose.yaml", "image: \"reg.local:5000/app\"\n")],
        &[("Dockerfile", "FROM rust:1.90 AS build\nFROM build\nFROM scratch\nFROM a@sha256:00\nFROM ${BASE}\n"), ("docker-compose.yml", "image: nginx:1.27 # latest is not used\n# image: nginx\n"), ("values.yml", "image: nginx\n")],
    ),
    (docker_socket, &[("docker-compose.prod.yml", "  - /var/run/docker.sock:/var/run/docker.sock\n")], &[("compose.yml", "# - /var/run/docker.sock\n"), ("run.sh", "ls /var/run/docker.sock\n")]),
    (privileged, &[("compose.yml", "  privileged: true\n"), ("docker-compose.yaml", "privileged: \"true\" # why\n")], &[("compose.yml", "privileged: false\n"), ("other.yml", "privileged: true\n")]),
    (debug_in_production, &[("settings_prod.py", "DEBUG = True\n"), ("config.production.yml", "  debug: true\n")], &[("settings.py", "DEBUG = True\n"), ("products.py", "DEBUG = True\n"), ("prod.py", "DEBUG = False\n# DEBUG = True\n")]),
    (any_host, &[("settings.py", "ALLOWED_HOSTS = ['*']\n")], &[("settings.py", "ALLOWED_HOSTS = ['example.org', '*.example.org']\n"), ("README.md", "ALLOWED_HOSTS = ['*']\n")]),
    (every_proxy, &[("app.js", "app.set('trust proxy', true);\n"), ("server.js", "  trustProxy: true,\n")], &[("app.js", "app.set('trust proxy', 'loopback');\n// app.set('trust proxy', true)\n")]),
    (any_origin_with_credentials, &[("app.js", "cors({ origin: '*', credentials: true })\n"), ("main.py", "allow_origins=['*'],\nallow_credentials=True,\n")], &[("app.js", "cors({ origin: '*' })\n"), ("app.js", "cors({ origin: 'https://a.example', credentials: true })\n")]),
];

#[test]
fn each_rule_finds_its_fixture_and_not_the_other() {
    for (i, (rule, found, not)) in CASES.iter().enumerate() {
        for (path, text) in *found {
            assert!(rule(path, text).is_some(), "rule {i}: {path}: {text}");
        }
        for (path, text) in *not {
            assert_eq!(rule(path, text), None, "rule {i}: {path}: {text}");
        }
    }
    for (name, yes) in [(".env", true), ("a/id_rsa", true), ("tls/Server.PEM", true), ("serviceAccountKey.json", true), (".env.example", false), ("id_rsa.pub", false)] {
        assert_eq!(secret_name(name), yes, "{name}");
    }
    assert!(key_file_open("id_rsa", 0o100644) && !key_file_open("id_rsa", 0o100600) && !key_file_open(".env", 0o100644) && !key_file_open("a.txt", 0o100644));
}

#[tokio::test]
async fn a_run_gives_one_finding_per_file_and_rule_with_no_content() {
    let r = rig();
    let t = planted(&r, "work", &[("id_rsa", "made up key text\n"), ("compose.yml", "services:\n  a:\n    image: nginx\n    privileged: true\n  b:\n    image: redis\n"), ("readme.txt", "hello\n")]);
    std::fs::set_permissions(PathBuf::from(&t.value).join("id_rsa"), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(run(&r, &t.id, "files").await.unwrap(), Outcome::Ran);
    let found = r.sec.store.findings(None, None, r.sec.now()).unwrap();
    let shape: Vec<(&str, &str)> = found.iter().map(|f| (f.severity.as_str(), f.place.as_str())).collect();
    assert_eq!(shape, [("high", "compose.yml:4"), ("medium", "id_rsa"), ("low", "compose.yml:3"), ("low", "id_rsa")]);
    for f in &found {
        let (_, text) = r.sec.store.evidence(&f.id, &f.evidence[0].sha256).unwrap();
        assert_eq!(text, f.place, "the place, never content");
        assert!(f.asset.is_some());
    }
    let assets = r.sec.store.assets(Some(&t.id)).unwrap();
    assert!(found.iter().all(|f| assets.iter().any(|a| Some(&a.id) == f.asset.as_ref())), "every finding names a stored asset");
    let none = direct(&r, &t, "files", |c| c.sandbox = std::sync::Arc::new(NoSandbox)).await;
    assert_eq!(none.outcome, Outcome::Skipped(NO_SANDBOX.into()));
}

fn open_ones(r: &super::test_rig::Rig) -> Vec<(String, String)> {
    let found = r.sec.store.findings(None, Some("open"), r.sec.now()).unwrap();
    found.into_iter().map(|f| (f.check, f.place)).collect()
}

/// A tracked file that is missing from the working tree or replaced by a link was not read: what was found in it stays. A file that
/// left git is not there any more.
#[tokio::test]
async fn a_tracked_file_that_is_missing_or_replaced_was_not_read() {
    let r = rig();
    let text = format!("GITHUB = \"{}\"\n", super::tests_code::token());
    let t = planted(&r, "work", &[("config.py", &text), ("compose.yml", "services:\n  a:\n    privileged: true\n"), ("id_rsa", "made up key text\n")]);
    let dir = PathBuf::from(&t.value);
    std::fs::set_permissions(dir.join("id_rsa"), std::fs::Permissions::from_mode(0o644)).unwrap();
    for check in ["secrets", "files"] {
        assert_eq!(run(&r, &t.id, check).await.unwrap(), Outcome::Ran);
    }
    let before = open_ones(&r);
    assert_eq!(before.len(), 4, "{before:?}");
    for replaced in [false, true] {
        for name in ["config.py", "compose.yml", "id_rsa"] {
            let _ = std::fs::remove_file(dir.join(name));
            if replaced {
                std::os::unix::fs::symlink("/dev/null", dir.join(name)).unwrap();
            }
        }
        for check in ["secrets", "files"] {
            r.pass(1);
            assert_eq!(run(&r, &t.id, check).await.unwrap(), Outcome::Ran);
            let note = r.sec.store.last_note(&t.id, check).unwrap().unwrap_or_default();
            assert!(note.contains(if replaced { "not regular files" } else { "gone" }), "{note}");
        }
        assert_eq!(open_ones(&r), before, "replaced: {replaced}");
    }
    let found = r.sec.store.findings(None, None, r.sec.now()).unwrap();
    let marked: Vec<&str> = found.iter().filter(|f| f.caveat.contains("Not read this time")).map(|f| f.place.as_str()).collect();
    assert_eq!(marked.len(), 3, "the key file was still seen by its name: {marked:?}");
    crate::seccheck::tests_code_runs::git(&dir, "rm", &["-q", "-f", "--cached", "--", "config.py", "compose.yml", "id_rsa"]);
    for check in ["secrets", "files"] {
        r.pass(1);
        assert_eq!(run(&r, &t.id, check).await.unwrap(), Outcome::Ran);
    }
    assert_eq!(open_ones(&r), Vec::<(String, String)>::new(), "a file that left git turns fixed");
}
