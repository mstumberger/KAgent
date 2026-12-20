//! The security review of the push step (workflows.md section 30.6): one address, recorded when the run started; the old remotes files and
//! a second URL refuse; a second destination receives nothing.

use std::path::Path;

use super::super::worktree_tests::{owner_git, raw};
use super::tests::{on, Rig, RUN};
use super::*;

/// A second bare repository that must receive nothing: its branch, if any.
fn evil() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(dir.path()).unwrap().join("evil.git").to_string_lossy().to_string();
    assert!(owner_git(dir.path()).args(["init", "-q", "--bare", &path]).status().unwrap().success());
    (dir, path)
}

fn tip(bare: &str) -> Option<String> {
    let o = owner_git(Path::new(bare)).args(["rev-parse", "--verify", "-q", &format!("refs/heads/kagent/{RUN}/t1")]).output().unwrap();
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn attempt(rig: &Rig, sha: &str) -> Result<(Facts, crate::gitsafe::push::PushOut), NotPushed> {
    let t = rig.target(sha, None);
    let f = facts(&t, &on(), Some(&rig.seam())).map_err(NotPushed::Refused)?;
    push(&t, &on(), &fingerprint(&f), Some(&rig.seam()))
}

#[test]
fn a_second_url_in_the_old_remotes_file_receives_nothing() {
    let rig = Rig::new();
    let one = rig.round(1);
    let (_keep, second) = evil();
    raw(&rig.project, &["config", "--unset", "remote.origin.url"]);
    let remotes = Path::new(&rig.project).join(".git/remotes");
    std::fs::create_dir_all(&remotes).unwrap();
    std::fs::write(remotes.join("origin"), format!("URL: {}\nURL: {second}\n", rig.remote)).unwrap();
    let r = attempt(&rig, &one);
    assert!(matches!(r, Err(NotPushed::Refused(ref why)) if why.contains("no URL in the config")), "{r:?}");
    // With the URL back in the config, the file itself refuses.
    raw(&rig.project, &["config", "remote.origin.url", &rig.remote]);
    let r = attempt(&rig, &one);
    assert!(matches!(r, Err(NotPushed::Refused(ref why)) if why.contains("remotes/origin")), "{r:?}");
    assert_eq!(tip(&second), None, "the second address received nothing");
    assert_eq!(rig.remote_tip(), None);
}

#[test]
fn a_branches_file_for_the_remote_refuses() {
    let rig = Rig::new();
    let one = rig.round(1);
    let (_keep, second) = evil();
    let branches = Path::new(&rig.project).join(".git/branches");
    std::fs::create_dir_all(&branches).unwrap();
    std::fs::write(branches.join("origin"), format!("{second}\n")).unwrap();
    let r = attempt(&rig, &one);
    assert!(matches!(r, Err(NotPushed::Refused(ref why)) if why.contains("branches/origin")), "{r:?}");
    assert_eq!(tip(&second), None);
}

#[test]
fn a_remote_pointed_elsewhere_during_the_run_is_refused_and_the_lookalike_receives_nothing() {
    let rig = Rig::new();
    let one = rig.round(1);
    let (_keep, lookalike) = evil();
    raw(&rig.project, &["remote", "set-url", "origin", &lookalike]);
    let r = attempt(&rig, &one);
    assert!(matches!(r, Err(NotPushed::Refused(ref why)) if why.contains("the remote changed during the run")), "{r:?}");
    assert_eq!(tip(&lookalike), None);
    // Put back as it was at the start: the push goes, to the recorded address only.
    raw(&rig.project, &["remote", "set-url", "origin", &rig.remote]);
    assert!(attempt(&rig, &one).unwrap().1.done);
    assert_eq!(rig.remote_tip().as_deref(), Some(one.as_str()));
    assert_eq!(tip(&lookalike), None);
}

#[test]
fn a_run_without_a_recorded_address_is_not_pushed() {
    let rig = Rig::new();
    let one = rig.round(1);
    let mut t = rig.target(&one, None);
    t.address = None;
    assert!(facts(&t, &on(), Some(&rig.seam())).unwrap_err().contains("recorded no push address"));
    assert_eq!(rig.remote_tip(), None);
}

#[test]
fn the_start_records_one_checked_address_or_refuses() {
    let rig = Rig::new();
    let seam = rig.seam();
    let a = record(&rig.project, "origin", Some(&seam)).unwrap();
    assert_eq!((a.remote.as_str(), a.url.as_str()), ("origin", rig.remote.as_str()));
    assert!(record(&rig.project, "nope", Some(&seam)).unwrap_err().contains("no URL in the config"));
    raw(&rig.project, &["config", "--add", "remote.origin.url", "/tmp/second.git"]);
    assert!(record(&rig.project, "origin", Some(&seam)).unwrap_err().contains("more than one URL"));
    raw(&rig.project, &["config", "--unset-all", "remote.origin.url"]);
    raw(&rig.project, &["config", "remote.origin.url", "https://user:hunter2@example.invalid/x.git"]);
    let e = record(&rig.project, "origin", Some(&seam)).unwrap_err();
    assert!(e.contains("credentials") && !e.contains("hunter2"), "{e}");
}

/// The push names the address itself, so a remote section named like that address would apply to it: refused, and it receives nothing.
#[test]
fn a_remote_section_named_like_the_address_is_refused() {
    let rig = Rig::new();
    let one = rig.round(1);
    let (_keep, second) = evil();
    raw(&rig.project, &["config", &format!("remote.{}.url", rig.remote), &second]);
    let r = attempt(&rig, &one);
    assert!(matches!(r, Err(NotPushed::Refused(ref why)) if why.contains("not a remote name")), "{r:?}");
    assert_eq!(tip(&second), None);
    assert_eq!(rig.remote_tip(), None);
}
