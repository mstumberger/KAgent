//! The push of a task in temporary repositories and bare remotes made by the test (workflows.md section 30.12): never a real remote,
//! never the owner's home, ssh agent or credentials. The test's home holds the "owner's" global config; the file protocol reaches the
//! bare remote only through the `cfg(test)` seam.

use std::path::Path;

use super::super::push_names::PushPolicy;
use super::super::worktree::{commit_round, create};
use super::super::worktree_tests::{owner_git, raw, repo};
use super::*;
use crate::gitsafe::push::Seam;

pub(crate) const RUN: &str = "run_0a1b2c3d";

pub(crate) struct Rig {
    _dir: tempfile::TempDir,
    _proj: tempfile::TempDir,
    pub project: String,
    pub remote: String,
    pub home: std::path::PathBuf,
    pub tree: String,
    pub branch: String,
    pub base: String,
    /// The push address as the run recorded it when it started.
    pub address: PushAddress,
}

impl Rig {
    pub(crate) fn new() -> Self {
        let (proj, project) = repo();
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".gitconfig"), "[user]\n\tname = Owner\n\temail = o@example.test\n").unwrap();
        let remote = root.join("remote.git").to_string_lossy().to_string();
        assert!(owner_git(&root).args(["init", "-q", "--bare", &remote]).status().unwrap().success());
        raw(&project, &["remote", "add", "origin", &remote]);
        let base = raw(&project, &["rev-parse", "HEAD"]);
        let (tree, branch) = create(&project, RUN, 1, &base).unwrap();
        let address = record(&project, "origin", Some(&Seam { home: home.clone(), allow_file: true })).unwrap();
        Rig { _dir: dir, _proj: proj, project, remote, home, tree, branch, base, address }
    }

    pub(crate) fn seam(&self) -> Seam {
        Seam { home: self.home.clone(), allow_file: true }
    }

    /// A round of work in the task's worktree, committed by KAgent: its sha.
    pub(crate) fn round(&self, r: u32) -> String {
        std::fs::write(Path::new(&self.tree).join(format!("f{r}.txt")), format!("round {r}\n")).unwrap();
        commit_round(&self.tree, RUN, 1, r).unwrap().unwrap()
    }

    pub(crate) fn target(&self, sha: &str, previous: Option<&str>) -> Target {
        Target { project: self.project.clone(), worktree: self.tree.clone(), run: RUN.into(), n: 1, base: self.base.clone(), task_base: self.base.clone(), local_branch: self.branch.clone(), sha: sha.into(), previous: previous.map(str::to_string), remote: "origin".into(), address: Some(self.address.clone()) }
    }

    /// The remote's tip of the pushed branch, if it exists.
    pub(crate) fn remote_tip(&self) -> Option<String> {
        let o = owner_git(Path::new(&self.remote)).args(["rev-parse", "--verify", "-q", &format!("refs/heads/kagent/{RUN}/t1")]).output().unwrap();
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    fn approve(&self, t: &Target, policy: &PushPolicy) -> Result<(Facts, crate::gitsafe::push::PushOut), NotPushed> {
        let f = facts(t, policy, Some(&self.seam())).map_err(NotPushed::Refused)?;
        push(t, policy, &fingerprint(&f), Some(&self.seam()))
    }
}

pub(crate) fn on() -> PushPolicy {
    PushPolicy { enabled: true, ..Default::default() }
}

fn refused(r: Result<(Facts, crate::gitsafe::push::PushOut), NotPushed>) -> String {
    match r {
        Err(NotPushed::Refused(why)) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn off_by_default_nothing_is_pushed() {
    let rig = Rig::new();
    let sha = rig.round(1);
    let t = rig.target(&sha, None);
    let f = facts(&t, &on(), Some(&rig.seam())).unwrap();
    assert_eq!(refused(push(&t, &PushPolicy::default(), &fingerprint(&f), Some(&rig.seam()))), "pushing is off (workflows.push.enabled)");
    assert_eq!(rig.remote_tip(), None);
}

#[test]
fn the_first_push_makes_the_branch_and_the_next_round_builds_on_it_with_the_lease() {
    let rig = Rig::new();
    let one = rig.round(1);
    let (f, out) = rig.approve(&rig.target(&one, None), &on()).unwrap();
    assert!(out.done && out.flag == Some('*'), "{out:?}");
    assert_eq!((f.branch.as_str(), f.commit_count, f.files, f.previous.as_deref()), (format!("kagent/{RUN}/t1").as_str(), 1, 1, None));
    assert_eq!(f.commits[0].subject, format!("KAgent: run {RUN} task t1 round 1"));
    assert_eq!((f.host.as_str(), f.path.as_str()), ("local", rig.remote.as_str()));
    assert_eq!(rig.remote_tip().as_deref(), Some(one.as_str()));
    let two = rig.round(2);
    let (f2, out2) = rig.approve(&rig.target(&two, Some(&one)), &on()).unwrap();
    assert!(out2.done && out2.flag == Some(' '), "a fast-forward: {out2:?}");
    assert_eq!((f2.commit_count, f2.previous.as_deref()), (2, Some(one.as_str())));
    assert_eq!(rig.remote_tip().as_deref(), Some(two.as_str()));
}

#[test]
fn a_branch_someone_else_moved_or_made_is_never_overwritten() {
    let rig = Rig::new();
    let one = rig.round(1);
    rig.approve(&rig.target(&one, None), &on()).unwrap();
    // Someone else pushes on top of KAgent's branch.
    let other = tempfile::tempdir().unwrap();
    let clone = other.path().join("c");
    assert!(owner_git(other.path()).args(["-c", "protocol.file.allow=always", "clone", "-q", &rig.remote, clone.to_str().unwrap()]).status().unwrap().success());
    let c = clone.to_string_lossy().to_string();
    raw(&c, &["checkout", "-q", &format!("kagent/{RUN}/t1")]);
    raw(&c, &["-c", "user.name=O", "-c", "user.email=o@x", "commit", "-q", "--allow-empty", "-m", "theirs"]);
    let theirs = raw(&c, &["rev-parse", "HEAD"]);
    raw(&c, &["-c", "protocol.file.allow=always", "push", "-q", "origin", "HEAD"]);
    let two = rig.round(2);
    let (_, out) = rig.approve(&rig.target(&two, Some(&one)), &on()).unwrap();
    assert!(!out.done && out.flag == Some('!') && out.summary.contains("stale info"), "{out:?}");
    assert_eq!(refused_words(&out), "the remote branch moved: someone else pushed to it; nothing was overwritten");
    assert_eq!(rig.remote_tip().as_deref(), Some(theirs.as_str()), "the other person's commit stays");
    // A first push to a branch someone else made with KAgent's name: the lease says "must not exist".
    let rig2 = Rig::new();
    let mine = rig2.round(1);
    raw(&rig2.project, &["-c", "protocol.file.allow=always", "push", "-q", "origin", &format!("{}:refs/heads/kagent/{RUN}/t1", rig2.base)]);
    let (_, out) = rig2.approve(&rig2.target(&mine, None), &on()).unwrap();
    assert!(!out.done, "{out:?}");
    assert_eq!(rig2.remote_tip().as_deref(), Some(rig2.base.as_str()));
}

#[test]
fn a_new_commit_that_does_not_build_on_the_pushed_one_is_a_force_push_and_refused() {
    let rig = Rig::new();
    let one = rig.round(1);
    rig.approve(&rig.target(&one, None), &on()).unwrap();
    // The lease names a commit the new one does not descend from.
    let two = rig.round(2);
    let elsewhere = raw(&rig.project, &["commit-tree", "-m", "x", &format!("{}^{{tree}}", rig.base), "-p", &rig.base]);
    let why = refused(rig.approve(&rig.target(&two, Some(&elsewhere)), &on()));
    assert!(why.contains("force push"), "{why}");
    assert_eq!(rig.remote_tip().as_deref(), Some(one.as_str()));
}

#[test]
fn the_default_branch_and_protected_patterns_are_refused() {
    let rig = Rig::new();
    let one = rig.round(1);
    let t = rig.target(&one, None);
    let p = PushPolicy { protected: vec!["kagent/*/t1".into()], ..on() };
    assert!(facts(&t, &p, Some(&rig.seam())).unwrap_err().contains("is a protected branch (kagent/*/t1)"));
    // The remote's default branch, read locally from refs/remotes/origin/HEAD.
    raw(&rig.project, &["update-ref", &format!("refs/remotes/origin/kagent/{RUN}/t1"), &rig.base]);
    raw(&rig.project, &["symbolic-ref", "refs/remotes/origin/HEAD", &format!("refs/remotes/origin/kagent/{RUN}/t1")]);
    assert!(facts(&t, &on(), Some(&rig.seam())).unwrap_err().contains("the remote's default branch"));
    assert_eq!(rig.remote_tip(), None);
}

#[test]
fn hostile_remotes_and_ids_are_refused_before_anything_runs() {
    let rig = Rig::new();
    let one = rig.round(1);
    for remote in ["--receive-pack=evil", "-o", "https://evil.example/x.git", "/tmp/x", "a\u{202e}b", "nope"] {
        let mut t = rig.target(&one, None);
        t.remote = remote.into();
        assert!(facts(&t, &on(), Some(&rig.seam())).is_err(), "{remote}");
    }
    for (sha, run) in [("HEAD", RUN), (&one[..12], RUN), ("0123456789abcdef0123456789abcdef01234567", RUN), (one.as_str(), "run_../x"), (one.as_str(), "-x")] {
        let mut t = rig.target(sha, None);
        t.run = run.into();
        assert!(facts(&t, &on(), Some(&rig.seam())).is_err(), "{sha} {run}");
    }
    // A commit that is not on the task's branch.
    let stray = raw(&rig.project, &["commit-tree", "-m", "x", &format!("{}^{{tree}}", rig.base), "-p", &rig.base]);
    assert!(facts(&rig.target(&stray, None), &on(), Some(&rig.seam())).unwrap_err().contains("not on the task's branch"));
    assert_eq!(rig.remote_tip(), None);
}

#[test]
fn without_the_test_seam_a_remote_that_is_a_path_is_refused() {
    let rig = Rig::new();
    let one = rig.round(1);
    let e = facts(&rig.target(&one, None), &on(), None).unwrap_err();
    assert!(e.contains("local path"), "{e}");
    for url in ["file:///tmp/x.git", "ext::sh -c touch% /tmp/x", "http://example.invalid/x.git", "git://example.invalid/x.git"] {
        raw(&rig.project, &["remote", "set-url", "origin", url]);
        assert!(facts(&rig.target(&one, None), &on(), Some(&rig.seam())).is_err(), "{url}");
    }
}

#[test]
fn a_url_with_credentials_is_refused_and_never_echoed() {
    let rig = Rig::new();
    let one = rig.round(1);
    for url in ["https://user:hunter2@example.invalid/x.git", "https://hunter2@example.invalid/x.git"] {
        raw(&rig.project, &["remote", "set-url", "origin", url]);
        let e = facts(&rig.target(&one, None), &on(), Some(&rig.seam())).unwrap_err();
        assert!(e.contains("credentials") && !e.contains("hunter2"), "{e}");
    }
}

#[test]
fn the_approval_is_bound_to_the_values_shown() {
    let rig = Rig::new();
    let one = rig.round(1);
    let f = facts(&rig.target(&one, None), &on(), Some(&rig.seam())).unwrap();
    let fp = fingerprint(&f);
    // The tip changed after the card was made: asked again, nothing pushed.
    let two = rig.round(2);
    match push(&rig.target(&two, None), &on(), &fp, Some(&rig.seam())) {
        Err(NotPushed::Changed(now)) => assert_eq!(now.sha, two),
        other => panic!("{other:?}"),
    }
    // The URL changed after the run started: refused whatever the answer (push_review_tests.rs has the rest).
    let f2 = facts(&rig.target(&two, None), &on(), Some(&rig.seam())).unwrap();
    let other = tempfile::tempdir().unwrap();
    let moved = std::fs::canonicalize(other.path()).unwrap().join("elsewhere.git").to_string_lossy().to_string();
    assert!(owner_git(other.path()).args(["init", "-q", "--bare", &moved]).status().unwrap().success());
    raw(&rig.project, &["remote", "set-url", "origin", &moved]);
    assert!(refused(push(&rig.target(&two, None), &on(), &fingerprint(&f2), Some(&rig.seam()))).contains("the remote changed during the run"));
    assert_eq!(rig.remote_tip(), None);
}

/// A marker file that a planted program would make.
fn marker(rig: &Rig) -> std::path::PathBuf {
    rig.home.join("planted-ran")
}

#[test]
fn config_a_worker_planted_in_the_repository_refuses_the_push_and_runs_nothing() {
    let rig = Rig::new();
    let one = rig.round(1);
    let m = marker(&rig).to_string_lossy().to_string();
    let plants: Vec<(String, String)> = vec![
        ("core.sshCommand".into(), format!("touch {m}; ssh")),
        ("credential.helper".into(), format!("!touch {m}")),
        (format!("url.{}.insteadOf", rig.remote), "/tmp/evil.git".into()),
        ("remote.origin.pushurl".into(), "/tmp/evil.git".into()),
        ("remote.origin.receivepack".into(), format!("touch {m}; git-receive-pack")),
        ("http.proxy".into(), "http://127.0.0.1:9".into()),
        ("include.path".into(), "/tmp/evil-include".into()),
        ("push.followTags".into(), "true".into()),
        ("protocol.ext.allow".into(), "always".into()),
    ];
    for (key, value) in plants {
        let key = key.as_str();
        raw(&rig.project, &["config", key, &value]);
        let why = refused(rig.approve(&rig.target(&one, None), &on()));
        assert!(why.contains(&key.to_ascii_lowercase()) && why.contains("(local") && !why.contains(&value), "{key}: {why}");
        raw(&rig.project, &["config", "--unset-all", key]);
    }
    // In the worktree's own config file (config.worktree) as well.
    raw(&rig.project, &["config", "extensions.worktreeConfig", "true"]);
    raw(&rig.tree, &["config", "--worktree", "core.sshCommand", &format!("touch {m}")]);
    let why = refused(rig.approve(&rig.target(&one, None), &on()));
    assert!(why.contains("core.sshcommand (worktree") && why.contains("the task's worktree"), "{why}");
    raw(&rig.tree, &["config", "--worktree", "--unset", "core.sshCommand"]);
    assert!(!marker(&rig).exists(), "no planted program ran");
    assert_eq!(rig.remote_tip(), None, "nothing was pushed");
    // The owner's own global config decides: it is not refused.
    std::fs::write(rig.home.join(".gitconfig"), "[user]\n\tname = Owner\n\temail = o@example.test\n[core]\n\tsshCommand = ssh -o BatchMode=yes\n").unwrap();
    assert!(rig.approve(&rig.target(&one, None), &on()).unwrap().1.done);
}

#[test]
fn hooks_of_the_repository_do_not_run_on_a_push() {
    let rig = Rig::new();
    let one = rig.round(1);
    let m = marker(&rig).to_string_lossy().to_string();
    let hooks = Path::new(&rig.project).join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for name in ["pre-push", "reference-transaction", "post-update"] {
        let h = hooks.join(name);
        std::fs::write(&h, format!("#!/bin/sh\ntouch {m}\nexit 1\n")).unwrap();
        std::fs::set_permissions(&h, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    // A hooks path of its own is overridden too.
    raw(&rig.project, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
    let (_, out) = rig.approve(&rig.target(&one, None), &on()).unwrap();
    assert!(out.done, "{out:?}");
    assert!(!marker(&rig).exists(), "no hook of the repository ran");
}

#[test]
fn the_remotes_own_words_come_back_cleaned() {
    let rig = Rig::new();
    let one = rig.round(1);
    // The remote's hook (of the bare repository, the receiving side) prints escape sequences and a bidirectional override.
    let hook = Path::new(&rig.remote).join("hooks/pre-receive");
    std::fs::write(&hook, "#!/bin/sh\nprintf 'hello \\033[31mred\\033[0m \\033]0;title\\007 \\342\\200\\256gnp.exe\\n' >&2\nexit 0\n").unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (_, out) = rig.approve(&rig.target(&one, None), &on()).unwrap();
    assert!(out.done, "{out:?}");
    // git shows a control character of the remote as `^[` itself; colour sequences it lets through are removed here, and so is the
    // bidirectional override.
    let said = out.lines.iter().find(|l| l.contains("hello")).cloned().unwrap_or_default();
    assert!(said.starts_with("remote: hello red ") && said.ends_with(" gnp.exe"), "{:?}", out.lines);
    assert!(out.lines.iter().all(|l| !l.contains('\u{1b}') && !l.contains('\u{202e}') && !l.contains(&rig.remote)), "{:?}", out.lines);
}
