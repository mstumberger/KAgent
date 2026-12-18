//! The rules of a check command, its hash, the files it names and the store of approvals (workflows.md sections 16.2 and 16.3).

use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::workflow::{emit, Definition, Kind};

fn cmd(argv: &[&str]) -> CheckCommand {
    CheckCommand { name: "unit".into(), argv: argv.iter().map(|s| s.to_string()).collect(), cwd: None, timeout: DEFAULT_TIMEOUT, required: true, env: Vec::new() }
}

fn known(_: Kind, _: &str) -> bool {
    true
}

const DEF: &str = "name: full\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n";

fn with_checks(checks: &str) -> Result<Definition, String> {
    Definition::parse(&format!("{DEF}checks:\n{checks}"), "full", &known)
}

#[test]
fn a_definition_names_its_checks_and_they_round_trip() {
    let d = with_checks("  - name: unit tests\n    argv: [cargo, test, \"--workspace\"]\n    cwd: crates\n    timeout: 900\n  - name: lint\n    argv: [\"./scripts/lint.sh\", \"a b\"]\n    required: false\n    env: [SSH_AUTH_SOCK]\n").unwrap();
    assert_eq!(d.checks.len(), 2);
    assert_eq!((d.checks[0].timeout, d.checks[0].required, d.checks[0].cwd.as_deref()), (900, true, Some("crates")));
    assert_eq!((d.checks[1].timeout, d.checks[1].required, d.checks[1].env.clone()), (DEFAULT_TIMEOUT, false, vec!["SSH_AUTH_SOCK".to_string()]));
    let text = emit::to_yaml(&d).unwrap();
    assert_eq!(Definition::parse(&text, "full", &known).unwrap(), d, "{text}");
    // The form's JSON takes the same field with the same sentences.
    let mut json = serde_json::to_value(&d).unwrap();
    assert_eq!(emit::from_json(&json, &known).unwrap(), d);
    json["checks"][0]["colour"] = "red".into();
    assert!(emit::from_json(&json, &known).unwrap_err().starts_with("checks[0]: unknown field `colour`"));
    // A definition without checks writes none and reads none.
    let plain = Definition::parse(DEF, "full", &known).unwrap();
    assert!(plain.checks.is_empty() && !emit::to_yaml(&plain).unwrap().contains("checks"));
}

#[test]
fn every_rule_names_the_field_and_root_or_destruction_is_refused() {
    let err = |c: &str| with_checks(c).unwrap_err();
    assert!(err("  - name: a\n    argv: []\n").starts_with("checks[0].argv: 1 to 32"));
    assert!(err("  - name: \"\"\n    argv: [x]\n").starts_with("checks[0].name"));
    assert!(err("  - name: a\n    argv: [x]\n    timeout: 0\n").starts_with("checks[0].timeout: 1 to 3600"));
    assert!(err("  - name: a\n    argv: [x]\n    timeout: 3601\n").starts_with("checks[0].timeout"));
    assert!(err("  - name: a\n    argv: [x]\n  - name: a\n    argv: [y]\n").starts_with("checks[1].name: 'a' is used"));
    assert!(err("  - name: a\n    argv: [x]\n    cwd: ../up\n").starts_with("checks[0].cwd"));
    assert!(err("  - name: a\n    argv: [x]\n    cwd: /etc\n").starts_with("checks[0].cwd"));
    assert!(err("  - name: a\n    argv: [x]\n    shell: true\n").contains("unknown field `shell`"));
    for name in ["KAGENT_TOKEN", "KAGENT_HOME", "OPENAI_API_KEY", "GITHUB_TOKEN", "DB_PASSWORD", "MY_SECRET", "AWS_CREDENTIALS", "lower", "1X"] {
        assert!(err(&format!("  - name: a\n    argv: [x]\n    env: [{name}]\n")).starts_with("checks[0].env"), "{name}");
    }
    for argv in ["[sudo, make, test]", "[/usr/bin/sudo, make]", "[doas, make]", "[pkexec, make]", "[env, run0, make]", "[sh, -c, \"sudo make test\"]", "[bash, -lc, \"make && sudo make install\"]", "[rm, -rf, build]", "[sh, -c, \"rm -rf / ; make\"]", "[sh, -c, \"make > /etc/passwd\"]", "[git, clean, -fdx]"] {
        let e = err(&format!("  - name: a\n    argv: {argv}\n"));
        assert!(e.starts_with("checks[0].argv: it "), "{argv}: {e}");
    }
    let nine: String = (0..9).map(|i| format!("  - name: c{i}\n    argv: [x]\n")).collect();
    assert!(err(&nine).starts_with("checks: at most 8"));
    // What a project's suite usually is passes.
    for argv in ["[cargo, test, --workspace]", "[npm, test]", "[make, test]", "[sh, -c, \"cd web && npx tsc --noEmit\"]", "[python3, -m, pytest, -q]"] {
        assert!(with_checks(&format!("  - name: a\n    argv: {argv}\n")).is_ok(), "{argv}");
    }
}

#[test]
fn the_hash_is_the_exact_command_and_one_byte_changes_it() {
    let base = cmd(&["cargo", "test"]);
    let h = base.hash();
    let mut named = base.clone();
    named.name = "another name".into();
    named.required = false;
    assert_eq!(named.hash(), h, "the name and `required` are not part of it");
    let variants: Vec<CheckCommand> = vec![
        cmd(&["cargo", "test "]),
        cmd(&["cargo", "tesT"]),
        cmd(&["cargo", "test", ""]).clone(),
        cmd(&["cargo test"]),
        CheckCommand { cwd: Some("crates".into()), ..base.clone() },
        CheckCommand { timeout: DEFAULT_TIMEOUT + 1, ..base.clone() },
        CheckCommand { env: vec!["SSH_AUTH_SOCK".into()], ..base.clone() },
    ];
    for v in variants {
        assert_ne!(v.hash(), h, "{v:?}");
    }
    let mut env = base.clone();
    env.env = vec!["B_VAR".into(), "A_VAR".into()];
    let mut sorted = base.clone();
    sorted.env = vec!["A_VAR".into(), "B_VAR".into()];
    assert_eq!(env.hash(), sorted.hash(), "the order of the names does not matter");
}

#[test]
fn the_files_a_command_names_are_inside_the_project_only() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    std::fs::create_dir_all(p.join("scripts")).unwrap();
    std::fs::write(p.join("scripts/check.sh"), "exit 0").unwrap();
    std::fs::write(p.join("run.py"), "").unwrap();
    std::os::unix::fs::symlink("/etc/hostname", p.join("scripts/out.sh")).unwrap();
    let c = cmd(&["./scripts/check.sh", "run.py", "--flag", "/etc/hostname", "scripts/out.sh", "missing.sh", "../x.sh"]);
    assert_eq!(c.named_files(p), vec!["scripts/check.sh".to_string(), "run.py".to_string()]);
    assert!(cmd(&["cargo", "test"]).named_files(p).is_empty(), "a program on PATH names no file");
}

#[test]
fn approvals_are_kept_by_project_and_hash_and_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("p");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("t.sh"), "exit 0").unwrap();
    let project = project.to_string_lossy().to_string();
    let store = ApprovalStore::new(dir.path().join("config/check-approvals.json"));
    let (a, b) = (cmd(&["sh", "t.sh"]), cmd(&["make", "test"]));
    assert_eq!(store.pending(&project, &[a.clone(), b.clone()]).len(), 2, "nothing approved yet");
    let made = store.approve(&project, std::slice::from_ref(&a), chrono::Utc::now()).unwrap();
    assert_eq!(made[0].files[0].path, "t.sh");
    assert_eq!(made[0].files[0].sha256.len(), 64);
    assert_eq!(store.pending(&project, &[a.clone(), b.clone()]), vec![&b]);
    assert!(store.pending("/another/project", std::slice::from_ref(&a)).len() == 1, "approved for one project only");
    let mode = std::fs::metadata(store.path()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert!(store.approve(&project, std::slice::from_ref(&a), chrono::Utc::now()).unwrap().is_empty(), "approved once");
    assert!(store.revoke(&made[0].id).unwrap());
    assert!(!store.revoke(&made[0].id).unwrap());
    assert_eq!(store.pending(&project, std::slice::from_ref(&a)).len(), 1, "revoked: asks again");
    // A file that cannot be read is no approval at all.
    store.approve(&project, std::slice::from_ref(&a), chrono::Utc::now()).unwrap();
    std::fs::write(store.path(), "{ not json").unwrap();
    assert!(store.list().is_empty() && store.find(&project, &a).is_none());
}

#[test]
fn the_environment_of_a_check_is_the_allowed_names_only() {
    let source = |k: &str| match k {
        "PATH" | "HOME" | "LANG" | "CARGO_HOME" | "SSH_AUTH_SOCK" | "KAGENT_TOKEN" | "OPENAI_API_KEY" | "EXTRA_ONE" => Some(format!("v-{k}")),
        _ => None,
    };
    let names = |env: Vec<(String, String)>| env.into_iter().map(|(k, _)| k).collect::<Vec<_>>();
    assert_eq!(names(step::scrubbed_env(&[], source)), ["PATH", "HOME", "LANG", "CARGO_HOME"]);
    assert_eq!(names(step::scrubbed_env(&["SSH_AUTH_SOCK".into(), "EXTRA_ONE".into(), "KAGENT_TOKEN".into(), "OPENAI_API_KEY".into(), "PATH".into()], source)), ["PATH", "HOME", "LANG", "CARGO_HOME", "SSH_AUTH_SOCK", "EXTRA_ONE"]);
}

#[test]
fn a_folder_is_confined_to_the_task() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    std::fs::create_dir_all(p.join("web")).unwrap();
    std::os::unix::fs::symlink("/tmp", p.join("out")).unwrap();
    let f = p.to_string_lossy().to_string();
    assert_eq!(step::confined(&f, Some("web")).unwrap(), std::fs::canonicalize(p.join("web")).unwrap());
    assert!(step::confined(&f, Some("out")).unwrap_err().contains("leads outside"));
    assert!(step::confined(&f, Some("missing")).unwrap_err().contains("not there"));
}

#[test]
fn the_changed_files_for_the_reviewer_never_run_a_filter_of_the_worktree() {
    // coders.md section 8.2: `diff --name-only <base>` against a working tree stands behind the guard.
    let (d, project) = crate::workflow::worktree_tests::repo();
    let raw = crate::workflow::worktree_tests::raw;
    let p = std::path::Path::new(&project);
    std::fs::write(p.join(".gitattributes"), "*.txt filter=evil\n").unwrap();
    std::fs::write(p.join("a.txt"), "x\n").unwrap();
    raw(&project, &["add", "."]);
    raw(&project, &["commit", "-q", "-m", "attributes"]);
    let base = raw(&project, &["rev-parse", "HEAD"]);
    assert_eq!(super::step::changed_in_tree(&project, &base), Ok(Vec::new()), "nothing planted: read");
    let mark = d.path().join("ran");
    raw(&project, &["config", "filter.evil.clean", &format!("touch '{}'; cat", mark.display())]);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(p.join("a.txt"), "y\n").unwrap();
    assert!(super::step::changed_in_tree(&project, &base).unwrap_err().contains("filter.evil.clean"));
    assert!(!mark.exists(), "the planted filter never ran");
}
