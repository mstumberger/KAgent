//! The sandbox policy per project and the terms an approval covers (workflows.md sections 23.4 and 23.5): a changed mode, grant or
//! network tick asks again; approvals from before the sandbox stay valid as unsandboxed; the deny list is enforced when set.

use super::*;

fn cmd(argv: &[&str]) -> CheckCommand {
    CheckCommand { name: "unit".into(), argv: argv.iter().map(|s| s.to_string()).collect(), cwd: None, timeout: super::super::DEFAULT_TIMEOUT, required: true, env: Vec::new() }
}

struct Rig {
    _dir: tempfile::TempDir,
    store: ApprovalStore,
    project: String,
    home: PathBuf,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let home = root.join("home/me");
    for d in [".cargo", ".rustup", ".ssh", ".config/kagent", "code/proj"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    let store = ApprovalStore::new(root.join("config/check-approvals.json")).with_forbidden(Forbidden::new(&home, &[home.join(".config/kagent")]));
    Rig { project: home.join("code/proj").to_string_lossy().to_string(), _dir: dir, store, home }
}

#[test]
fn a_new_project_is_sandboxed_and_any_change_of_the_terms_asks_again() {
    let r = rig();
    let c = cmd(&["cargo", "test"]);
    let e = r.store.effective(&r.project);
    assert_eq!((e.policy.mode, e.set, e.legacy), (SandboxMode::Sandboxed, false, false));
    r.store.approve(&r.project, std::slice::from_ref(&c), Utc::now()).unwrap();
    assert!(r.store.find(&r.project, &c).is_some() && r.store.pending(&r.project, std::slice::from_ref(&c)).is_empty());
    let key = r.store.key(&r.project, &c);
    // A grant: asks again, and the key changes.
    r.store.set_policy(&r.project, SandboxMode::Sandboxed, &["~/.cargo".into()], &[], Utc::now()).unwrap();
    assert!(r.store.find(&r.project, &c).is_none() && r.store.find_command(&r.project, &c).is_some());
    assert_eq!(r.store.pending(&r.project, std::slice::from_ref(&c)).len(), 1);
    assert_ne!(r.store.key(&r.project, &c), key);
    r.store.approve(&r.project, std::slice::from_ref(&c), Utc::now()).unwrap();
    assert_eq!(r.store.find(&r.project, &c).unwrap().sandbox.unwrap().grants, vec![r.home.join(".cargo").to_string_lossy().to_string()]);
    assert_eq!(r.store.list().len(), 1, "replaced, not added");
    // The network tick of this command: asks again.
    r.store.set_policy(&r.project, SandboxMode::Sandboxed, &["~/.cargo".into()], &[c.hash()], Utc::now()).unwrap();
    assert!(r.store.find(&r.project, &c).is_none());
    assert!(r.store.terms(&r.project, &c).network);
    r.store.approve(&r.project, std::slice::from_ref(&c), Utc::now()).unwrap();
    // Not sandboxed: asks again; the same set back to what it was asks again too.
    r.store.set_policy(&r.project, SandboxMode::Unsandboxed, &[], &[], Utc::now()).unwrap();
    assert!(r.store.find(&r.project, &c).is_none());
    assert_eq!(r.store.terms(&r.project, &c), Terms::unsandboxed());
    // Another command's tick does not touch this one.
    r.store.set_policy(&r.project, SandboxMode::Sandboxed, &["~/.cargo".into()], &[cmd(&["make"]).hash()], Utc::now()).unwrap();
    assert!(!r.store.terms(&r.project, &c).network);
}

#[test]
fn approvals_from_before_the_sandbox_stay_valid_as_unsandboxed() {
    let r = rig();
    let c = cmd(&["make", "test"]);
    let legacy = format!("{{\"approvals\": [{{\"id\": \"ca_1\", \"project\": \"{}\", \"hash\": \"{}\", \"name\": \"unit\", \"argv\": [\"make\", \"test\"], \"timeout\": 600, \"approvedAt\": \"2026-12-01T08:00:00Z\"}}]}}", r.project, c.hash());
    std::fs::create_dir_all(r.store.path().parent().unwrap()).unwrap();
    std::fs::write(r.store.path(), legacy).unwrap();
    let e = r.store.effective(&r.project);
    assert_eq!((e.policy.mode, e.set, e.legacy), (SandboxMode::Unsandboxed, false, true));
    assert!(r.store.find(&r.project, &c).is_some(), "valid, as what was approved: unsandboxed");
    // Another project without approvals is sandboxed.
    assert_eq!(r.store.effective("/elsewhere").policy.mode, SandboxMode::Sandboxed);
    // A new command approved there keeps the project unsandboxed (pinned), never upgraded behind the owner's back.
    r.store.approve(&r.project, &[cmd(&["make", "lint"])], Utc::now()).unwrap();
    let e = r.store.effective(&r.project);
    assert_eq!((e.policy.mode, e.set), (SandboxMode::Unsandboxed, true));
    assert!(r.store.find(&r.project, &c).is_some());
    // Switching to sandboxed asks again for both.
    r.store.set_policy(&r.project, SandboxMode::Sandboxed, &[], &[], Utc::now()).unwrap();
    assert!(r.store.find(&r.project, &c).is_none());
}

#[test]
fn the_deny_list_is_enforced_when_the_owner_sets_a_grant() {
    let r = rig();
    for g in ["~/.ssh", "~/.config/kagent", "~", "/", "~/code/proj", "~/code", "~/nope", "relative"] {
        let e = r.store.set_policy(&r.project, SandboxMode::Sandboxed, &[g.into()], &[], Utc::now()).unwrap_err();
        assert!(!e.is_empty(), "{g}");
    }
    assert!(!r.store.effective(&r.project).set, "nothing was stored by a refused set");
    assert!(r.store.set_policy(&r.project, SandboxMode::Sandboxed, &[], &["not-a-hash".into()], Utc::now()).is_err());
    let many: Vec<String> = (0..17).map(|_| "~/.cargo".to_string()).collect();
    assert!(r.store.set_policy(&r.project, SandboxMode::Sandboxed, &many, &[], Utc::now()).unwrap_err().contains("at most"));
    let p = r.store.set_policy(&r.project, SandboxMode::Sandboxed, &["~/.rustup".into(), "~/.cargo".into(), "~/.cargo".into()], &[], Utc::now()).unwrap();
    assert_eq!(p.grants.len(), 2, "canonical, sorted, once each");
    assert_eq!(r.store.projects().len(), 1);
}
