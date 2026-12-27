//! A coder run in its own worktree (coders.md section 8; security work): fake tools in temporary git repositories, never a real coder.
//! Two runs at once, the owner's checkout byte for byte, a folder that is no repository, plan and resumed runs. Part of `tests.rs`.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use kagent_core::agent::children::{ChildStatus, CoderIsolation, CoderLauncher, CoderMode, CoderProfile, CoderRequest};

use super::{rig, Rig};

fn git(dir: &Path, args: &[&str]) -> String {
    // The developer's own configuration (signing, hooks, LFS) never changes the test's git.
    let o = Command::new("git").arg("-C").arg(dir).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// The rig's project as a repository with one commit, its own identity, and the owner's work in progress in it.
pub fn repo(r: &Rig) {
    let p = r.project.as_path();
    git(p, &["init", "-q"]);
    git(p, &["config", "user.email", "o@example.test"]);
    git(p, &["config", "user.name", "Owner"]);
    std::fs::write(p.join("README.md"), "hello\n").unwrap();
    git(p, &["add", "README.md"]);
    git(p, &["commit", "-q", "-m", "first"]);
    std::fs::write(p.join("README.md"), "hello\nmine\n").unwrap();
    std::fs::write(p.join("staged.txt"), "s\n").unwrap();
    git(p, &["add", "staged.txt"]);
    std::fs::write(p.join("untracked.txt"), "u\n").unwrap();
}

/// HEAD, the index file, `git status` and every file of the checkout outside `.git` and `.kagent`.
pub fn snapshot(project: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    all.insert(".git/HEAD".into(), std::fs::read(project.join(".git/HEAD")).unwrap());
    all.insert(".git/index".into(), std::fs::read(project.join(".git/index")).unwrap());
    all.insert("status".into(), git(project, &["status", "--porcelain"]).into_bytes());
    fn walk(dir: &Path, root: &Path, all: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let rel = e.path().strip_prefix(root).unwrap().to_string_lossy().to_string();
            if rel == ".git" || rel == ".kagent" {
                continue;
            }
            if e.path().is_dir() {
                walk(&e.path(), root, all);
            } else {
                all.insert(rel, std::fs::read(e.path()).unwrap());
            }
        }
    }
    walk(project, project, &mut all);
    all
}

fn wants(r: &Rig, description: &str, isolation: CoderIsolation) -> CoderRequest {
    CoderRequest { isolation, ..r.request(description) }
}

async fn coder(r: &Rig, id: &str) -> kagent_core::agent::children::CoderMeta {
    r.agent.store().meta(id).await.unwrap().coder.unwrap()
}

/// The fake tool writes a file named after its process into its working folder, once the test says go.
fn writer(r: &Rig) {
    r.tool("while [ ! -f $OUT/go ]; do sleep 0.05; done\npwd > $OUT/cwd-$$\necho \"from $$\" > ran-$$.txt\necho 'more' >> README.md\necho '{\"k\":\"final\",\"ok\":true,\"text\":\"wrote it\"}'");
}

#[tokio::test]
async fn two_runs_at_once_get_two_worktrees_and_the_owners_checkout_stays_byte_for_byte() {
    let r = rig().await;
    repo(&r);
    writer(&r);
    let before = snapshot(&r.project);
    let a = r.agent.start_coder(wants(&r, "job-wt-a", CoderIsolation::Required)).await.unwrap();
    let b = r.agent.start_coder(wants(&r, "job-wt-b", CoderIsolation::IfRepo)).await.unwrap();
    let (ma, mb) = (coder(&r, &a.id).await, coder(&r, &b.id).await);
    let (wa, wb) = (ma.worktree.clone().unwrap(), mb.worktree.clone().unwrap());
    assert_ne!(wa, wb);
    assert!(wa.starts_with(&format!("{}/.kagent/worktrees/coder-", r.project.display())), "{wa}");
    assert!(ma.branch.as_deref().unwrap().starts_with("kagent/coder/") && ma.branch != mb.branch);
    assert_eq!(ma.project, r.project.display().to_string(), "the project stays the project");
    assert!(ma.dirty_project, "the owner's work in progress is named");
    assert_eq!(r.agent.store().meta(&a.id).await.unwrap().project.as_deref(), Some(wa.as_str()), "the run's folder is its worktree");
    // Both branches exist while the runs go on.
    for m in [&ma, &mb] {
        git(&r.project, &["rev-parse", "--verify", &format!("refs/heads/{}", m.branch.as_deref().unwrap())]);
    }
    std::fs::write(r.out("go"), "").unwrap();
    r.wait(&a.id, ChildStatus::Done).await;
    r.wait(&b.id, ChildStatus::Done).await;
    let cwds: Vec<String> = std::fs::read_dir(r.dir.path().join("out")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("cwd-")).map(|e| std::fs::read_to_string(e.path()).unwrap().trim().to_string()).collect();
    assert_eq!(cwds.len(), 2);
    assert!(cwds.contains(&wa) && cwds.contains(&wb), "each tool ran in its own worktree: {cwds:?}");
    assert_eq!(snapshot(&r.project), before, "HEAD, the index, the status and every file of the checkout are as they were");
    assert!(Path::new(&wa).is_dir() && Path::new(&wb).is_dir(), "nothing is removed after the run");
    assert_eq!(git(&r.project, &["log", "-1", "--format=%s", ma.branch.as_deref().unwrap()]), format!("KAgent: coder run {}", &wa[wa.len() - 8..]), "what it left is committed on its own branch");
    assert_eq!(std::fs::read_to_string(Path::new(&wa).join("README.md")).unwrap(), "hello\nmore\n", "the run started from the commit, without the owner's change");
    // The review (coders.md section 8.3): on `coder.review`, through the route's reader, and in the report to the parent.
    let review = super::super::review::review_of(&r.agent, &a.id).await.expect("a review");
    assert_eq!((review.branch.as_deref(), review.worktree.as_deref(), review.base.as_deref()), (ma.branch.as_deref(), Some(wa.as_str()), ma.base.as_deref()));
    assert_eq!((review.tool.as_str(), review.profile.as_str(), review.commit_count, review.changed_count), ("claude", "claude-edit", 1, 2));
    assert!(review.changed.iter().any(|c| c.path == "README.md" && c.added == Some(1) && c.removed == Some(0)), "{:?}", review.changed);
    assert!(review.changed.iter().any(|c| c.path.starts_with("ran-") && c.added == Some(1)), "{:?}", review.changed);
    assert!(review.dirty_project && review.status.is_empty());
    assert_eq!(review.diff.as_ref().map(|d| (d.from.as_str(), d.to.as_deref())), Some((ma.base.as_deref().unwrap(), ma.branch.as_deref())));
    let (_, end, _) = r.agent.child_of(&r.parent, &a.id).unwrap();
    let detail = end.unwrap().detail;
    assert!(detail.starts_with("claude in coder-") && detail.contains(&format!("\nreview: branch {} from ", ma.branch.as_deref().unwrap())), "{detail}");
    assert!(detail.contains("1 commit, 2 files changed (+2 -0)") && detail.contains("\"README.md\" +1 -0") && detail.ends_with("Nothing was merged or pushed: taking it over is the owner's decision."), "{detail}");
    assert!(super::super::review::review_of(&r.agent, &r.parent).await.is_none(), "a session that is not a coder run has none");
}

#[test]
fn the_reports_lines_quote_names_as_data_and_a_plain_folder_adds_none() {
    use kagent_core::workflow::coder_tree::{Changed, CoderReview, DiffRange};
    let mut r = CoderReview { branch: Some("kagent/coder/0a1b2c3d".into()), base: Some("0123456789abcdef".into()), commit_count: 1, changed_count: 2, diff: Some(DiffRange { project: "/p".into(), from: "0123".into(), to: None }), ..Default::default() };
    r.changed = vec![Changed { path: "a\"b`c.rs".into(), added: Some(2), removed: Some(1) }, Changed { path: "img.png".into(), added: None, removed: None }];
    r.lines_added = 2;
    r.lines_removed = 1;
    let lines = super::super::review::report_lines(&r);
    assert!(lines.starts_with("review: branch kagent/coder/0a1b2c3d from 0123456789ab, 1 commit, 2 files changed (+2 -1)"), "{lines}");
    assert!(lines.contains("\n| files (names from git, data): \"a'b'c.rs\" +2 -1, \"img.png\" binary"), "{lines}");
    // The counts are the review's, not the cut list's; a long name is cut to about 100 characters (security review 2026-12-18).
    let mut big = r.clone();
    big.changed = (0..200).map(|i| Changed { path: format!("{i}-{}", "n".repeat(300)), added: Some(1), removed: Some(0) }).collect();
    (big.changed_count, big.lines_added, big.lines_removed) = (250, 900, 40);
    let lines = super::super::review::report_lines(&big);
    assert!(lines.contains("250 files changed (+900 -40)") && lines.contains(", and 230 more"), "{lines}");
    let files = lines.lines().find(|l| l.contains("files (names from git")).unwrap();
    assert!(files.starts_with("| ") && files.len() < 20 * 120 + 200, "{} chars", files.len());
    assert!(lines.lines().filter(|l| l.contains("nnnn")).all(|l| l.starts_with("| ")), "every line with names from the run is marked");
    r.diff = None;
    assert_eq!(super::super::review::report_lines(&r), "", "no repository: nothing to add");
}

#[tokio::test]
async fn a_folder_that_is_no_repository_runs_there_by_the_setting_and_is_refused_when_a_worktree_is_demanded() {
    let r = rig().await;
    let child = r.agent.start_coder(wants(&r, "job-plain-dir", CoderIsolation::IfRepo)).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    let m = coder(&r, &child.id).await;
    assert_eq!((m.worktree, m.branch), (None, None));
    assert_eq!(r.agent.store().meta(&child.id).await.unwrap().project.as_deref(), Some(r.project.display().to_string().as_str()));
    let review = super::super::review::review_of(&r.agent, &child.id).await.expect("a review of a plain folder");
    assert!(review.diff.is_none() && review.changed.is_empty() && review.branch.is_none());
    assert_eq!(r.agent.child_of(&r.parent, &child.id).unwrap().1.unwrap().detail, "claude in project", "nothing to compare, nothing added to the report");
    let before = r.agent.children_of(&r.parent).len();
    let e = r.agent.start_coder(wants(&r, "job-demanded", CoderIsolation::Required)).await.unwrap_err().to_string();
    assert!(e.contains("not a git repository"), "{e}");
    assert_eq!(r.agent.children_of(&r.parent).len(), before, "no child was made");
    assert!(!r.project.join(".kagent").exists());
}

#[tokio::test]
async fn a_plan_run_and_a_run_told_no_work_in_the_folder_and_a_resume_cannot_demand_a_worktree() {
    let r = rig().await;
    repo(&r);
    let plan = CoderProfile { name: "claude-plan".into(), mode: CoderMode::Plan, ..super::profile() };
    let p = r.agent.start_coder(CoderRequest { profile: plan, ..wants(&r, "job-plan", CoderIsolation::Required) }).await.unwrap();
    let n = r.agent.start_coder(wants(&r, "job-none", CoderIsolation::None)).await.unwrap();
    for id in [&p.id, &n.id] {
        r.wait(id, ChildStatus::Done).await;
        assert_eq!(coder(&r, id).await.worktree, None);
    }
    assert!(!r.project.join(".kagent").exists(), "no worktree was made");
    let e = r.agent.start_coder(CoderRequest { resume: Some("0199a213-81c0-7800-8aa1-bbab2a035a53".into()), ..wants(&r, "job-resume", CoderIsolation::Required) }).await.unwrap_err().to_string();
    assert!(e.contains("cannot have a worktree"), "{e}");
}

#[tokio::test]
async fn the_owners_setting_is_the_launchers_default_and_is_on_unless_he_turns_it_off() {
    let r = rig().await;
    assert!(r.coders.worktree_default());
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"worktree": false}})).unwrap();
    assert!(!r.coders.worktree_default());
}

#[tokio::test]
async fn a_run_that_left_nothing_loses_its_worktree_and_a_project_at_the_cap_gets_none() {
    let r = rig().await;
    repo(&r);
    r.tool("echo '{\"k\":\"final\",\"ok\":true,\"text\":\"nothing to do\"}'");
    let a = r.agent.start_coder(wants(&r, "job-empty", CoderIsolation::Required)).await.unwrap();
    let m = coder(&r, &a.id).await;
    r.wait(&a.id, ChildStatus::Done).await;
    let review = super::super::review::review_of(&r.agent, &a.id).await.expect("a review");
    assert!(review.removed && review.diff.is_none(), "{review:?}");
    assert!(!Path::new(m.worktree.as_deref().unwrap()).exists());
    assert_eq!(git(&r.project, &["branch", "--list", m.branch.as_deref().unwrap()]), "", "its branch is gone too");
    let detail = r.agent.child_of(&r.parent, &a.id).unwrap().1.unwrap().detail;
    assert!(detail.contains("review: the run left no change: its worktree and its branch kagent/coder/"), "{detail}");
    // A kept worktree (it has work) counts against the cap; its size and that its build output stays are said.
    writer(&r);
    std::fs::write(r.out("go"), "").unwrap();
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"maxWorktrees": 1}})).unwrap();
    let b = r.agent.start_coder(wants(&r, "job-kept", CoderIsolation::IfRepo)).await.unwrap();
    r.wait(&b.id, ChildStatus::Done).await;
    let review = super::super::review::review_of(&r.agent, &b.id).await.unwrap();
    assert!(!review.removed && review.worktree_bytes.is_some_and(|n| n > 0), "{review:?}");
    assert!(review.notes.iter().any(|n| n.contains("build output too") && n.contains("KAgent does not remove it")), "{:?}", review.notes);
    let before = r.agent.children_of(&r.parent).len();
    for isolation in [CoderIsolation::IfRepo, CoderIsolation::Required] {
        let e = r.agent.start_coder(wants(&r, "job-over", isolation)).await.unwrap_err().to_string();
        assert!(e.contains("the cap is 1 (coders.maxWorktrees)") && e.contains("coder_sessions"), "{e}");
    }
    assert_eq!(r.agent.children_of(&r.parent).len(), before, "no child was made, and the owner's checkout was not used instead");
}

#[tokio::test]
async fn in_a_git_project_every_reason_for_no_worktree_is_an_error_never_a_run_in_the_owners_checkout() {
    // coders.md section 8.1 (second review): the second call, with `worktree: false`, goes through the in-place card and key.
    let r = rig().await;
    repo(&r);
    let mark = r.dir.path().join("smudged");
    git(&r.project, &["config", "filter.evil.smudge", &format!("touch {}", mark.display())]);
    let before = r.agent.children_of(&r.parent).len();
    for isolation in [CoderIsolation::IfRepo, CoderIsolation::Required] {
        let e = r.agent.start_coder(wants(&r, "job-filter", isolation)).await.unwrap_err().to_string();
        assert!(e.contains("filter.evil.smudge") && e.contains("call again with `worktree: false`"), "{e}");
    }
    git(&r.project, &["config", "--unset", "filter.evil.smudge"]);
    std::fs::create_dir_all(r.project.join("sub")).unwrap();
    let sub = CoderRequest { project: r.project.join("sub"), ..wants(&r, "job-sub", CoderIsolation::IfRepo) };
    let e = r.agent.start_coder(sub).await.unwrap_err().to_string();
    assert!(e.contains("not the root") && e.contains("call again with `worktree: false`"), "{e}");
    assert_eq!(r.agent.children_of(&r.parent).len(), before, "no child was made");
    assert!(!mark.exists(), "the filter never ran");
}

#[tokio::test]
async fn a_run_a_gone_daemon_left_in_its_worktree_is_committed_and_named_to_the_parent() {
    // coders.md section 8.5: after a restart the parent learns the branch, the folder and what the run left there.
    let r = rig().await;
    repo(&r);
    let project = r.project.display().to_string();
    let tree = kagent_core::workflow::coder_tree::create(&project, 10, || "0000aa01".into()).unwrap();
    std::fs::write(Path::new(&tree.path).join("half.txt"), "half done\n").unwrap();
    let mut meta = r.agent.store().create_with("job-gone", kagent_core::session::SessionOrigin::Subagent, Some(r.parent.clone())).await.unwrap();
    meta.project = Some(tree.path.clone());
    meta.coder = Some(kagent_core::agent::children::CoderMeta { tool: kagent_core::agent::children::CoderTool::Claude, session_id: None, profile: "claude-edit".into(), model_asked: None, model_used: None, project: project.clone(), resume: None, worktree: Some(tree.path.clone()), branch: Some(tree.branch.clone()), base: Some(tree.base.clone()), dirty_project: true, lfs: false, review: None });
    r.agent.store().save_meta(&meta).await.unwrap();
    let record = super::super::runner::Record { id: meta.id.clone(), pid: None, started_at: chrono::Utc::now(), daemon_pid: 1, parent: r.parent.clone(), title: "job-gone".into(), profile: "claude-edit".into(), project: tree.path.clone(), command: "claude".into(), ended: false };
    super::super::runner::write_record(&r.dir.path().join("data"), &record);
    assert_eq!(r.coders.recover().await, 1);
    let stored = r.messages(&r.parent).await.pop().unwrap().content;
    assert!(stored.contains("review: branch kagent/coder/0000aa01 from ") && stored.contains("\"half.txt\" +1 -0"), "{stored}");
    assert!(stored.contains(&tree.path), "the folder is named: {stored}");
    assert_eq!(git(&r.project, &["log", "-1", "--format=%s", "kagent/coder/0000aa01"]), "KAgent: coder run 0000aa01");
    assert!(Path::new(&tree.path).join("half.txt").exists(), "nothing is removed at a restart");
    let review = super::super::review::review_of(&r.agent, &meta.id).await.expect("the review is recorded");
    assert_eq!(review.commit_count, 1);
}

#[tokio::test]
async fn a_filter_planted_in_a_left_worktree_is_not_run_by_the_recovery() {
    // coders.md section 8.0: KAgent's own git after a restart never runs what the run planted.
    let r = rig().await;
    repo(&r);
    let project = r.project.display().to_string();
    let tree = kagent_core::workflow::coder_tree::create(&project, 10, || "0000aa02".into()).unwrap();
    let w = Path::new(&tree.path);
    std::fs::write(w.join(".gitattributes"), "*.txt filter=evil\n").unwrap();
    std::fs::write(w.join("a.txt"), "x\n").unwrap();
    kagent_core::workflow::coder_tree::commit_end(&tree).unwrap().unwrap();
    let mark = r.dir.path().join("ran-evil");
    git(&r.project, &["config", "extensions.worktreeConfig", "true"]);
    git(w, &["config", "--worktree", "filter.evil.clean", &format!("touch {}; cat", mark.display())]);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(w.join("a.txt"), "x\n").unwrap();
    std::fs::write(w.join("new.txt"), "y\n").unwrap();
    let mut meta = r.agent.store().create_with("job-planted", kagent_core::session::SessionOrigin::Subagent, Some(r.parent.clone())).await.unwrap();
    meta.project = Some(tree.path.clone());
    meta.coder = Some(kagent_core::agent::children::CoderMeta { tool: kagent_core::agent::children::CoderTool::Claude, session_id: None, profile: "claude-edit".into(), model_asked: None, model_used: None, project: project.clone(), resume: None, worktree: Some(tree.path.clone()), branch: Some(tree.branch.clone()), base: Some(tree.base.clone()), dirty_project: true, lfs: false, review: None });
    r.agent.store().save_meta(&meta).await.unwrap();
    let record = super::super::runner::Record { id: meta.id.clone(), pid: None, started_at: chrono::Utc::now(), daemon_pid: 1, parent: r.parent.clone(), title: "job-planted".into(), profile: "claude-edit".into(), project: tree.path.clone(), command: "claude".into(), ended: false };
    super::super::runner::write_record(&r.dir.path().join("data"), &record);
    assert_eq!(r.coders.recover().await, 1);
    let stored = r.messages(&r.parent).await.pop().unwrap().content;
    assert!(stored.contains("kagent/coder/0000aa02") && stored.contains("not read"), "{stored}");
    assert!(!mark.exists(), "the planted filter never ran");
    assert_eq!(git(&r.project, &["log", "-1", "--format=%s", "kagent/coder/0000aa02"]), "KAgent: coder run 0000aa02", "nothing more was committed");
}

#[tokio::test]
async fn a_run_that_ended_while_kagent_was_stopping_is_not_called_interrupted() {
    // Nit of the third review: the record says the run had ended; the next start says so and names the branch.
    let r = rig().await;
    repo(&r);
    let project = r.project.display().to_string();
    let tree = kagent_core::workflow::coder_tree::create(&project, 10, || "0000aa03".into()).unwrap();
    let mut meta = r.agent.store().create_with("job-ended", kagent_core::session::SessionOrigin::Subagent, Some(r.parent.clone())).await.unwrap();
    meta.project = Some(tree.path.clone());
    meta.coder = Some(kagent_core::agent::children::CoderMeta { tool: kagent_core::agent::children::CoderTool::Claude, session_id: None, profile: "claude-edit".into(), model_asked: None, model_used: None, project: project.clone(), resume: None, worktree: Some(tree.path.clone()), branch: Some(tree.branch.clone()), base: Some(tree.base.clone()), dirty_project: false, lfs: false, review: None });
    r.agent.store().save_meta(&meta).await.unwrap();
    let record = super::super::runner::Record { id: meta.id.clone(), pid: None, started_at: chrono::Utc::now(), daemon_pid: 1, parent: r.parent.clone(), title: "job-ended".into(), profile: "claude-edit".into(), project: tree.path.clone(), command: "claude".into(), ended: true };
    super::super::runner::write_record(&r.dir.path().join("data"), &record);
    assert_eq!(r.coders.recover().await, 1);
    let stored = r.messages(&r.parent).await.pop().unwrap().content;
    assert!(stored.contains("ended while KAgent was stopping") && stored.contains("its work stays on branch kagent/coder/0000aa03"), "{stored}");
    assert!(!stored.contains("interrupted") && !stored.contains("failed in"), "{stored}");
}
