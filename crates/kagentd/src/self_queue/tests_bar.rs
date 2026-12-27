//! A self build (factory.md sections 10.6 to 10.8, security work) on the desk's fake `claude`, the workflow engine and a git repository of
//! a temporary folder: who may build a `security` ticket, the branch `self/<key>-<slug>`, the owner's checkout, branches, config and data
//! byte for byte unchanged, the real diff checked again, one at a time and the day's cap, and the daemon's own checkout.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;

use super::bar::{built_from, slug, unit_paths, Built};
use super::tests::{accepted, on, queue_at, saturday};
use crate::tickets::desk::go::{Caller, NEEDS_CLICK, ONLY_OWNER, SECURITY_ALONE};
use crate::tickets::desk::settings::Build;
use crate::tickets::desk::tests::Rig;
use crate::tickets::desk::tests_go::build_rig;
use crate::tickets::desk::{DeskError, Phase};
use crate::tickets::State;

/// Every file under `dir` (but `skip`) with its bytes.
fn files(dir: &Path, skip: &[&str]) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let rel = p.strip_prefix(dir).unwrap().to_path_buf();
            if skip.iter().any(|s| rel.starts_with(s)) {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else {
                out.insert(rel, std::fs::read(&p).unwrap_or_default());
            }
        }
    }
    out
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let o = std::process::Command::new("git").args(args).current_dir(dir).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// The owner's branches (not the runs' own), his HEAD and his checkout's status.
fn owner_refs(dir: &Path) -> String {
    let refs = git_out(dir, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]);
    let mine: Vec<&str> = refs.lines().filter(|l| !l.starts_with("refs/heads/self/") && !l.starts_with("refs/heads/kagent/")).collect();
    format!("{}\n{}\n{}", mine.join("\n"), git_out(dir, &["rev-parse", "HEAD"]), git_out(dir, &["status", "--porcelain"]))
}

async fn planned(r: &Rig, title: &str) -> (String, String) {
    let t = accepted(r, title);
    r.desk.start(&t.key, crate::tickets::desk::Trigger::Click, None).await.unwrap();
    let e = r.phase(&t.key, Phase::Planned).await;
    (t.key, e.plan_hash.unwrap())
}

async fn checked(r: &Rig, key: &str) -> crate::tickets::desk::store::AfterBuild {
    let end = Instant::now() + Duration::from_secs(90);
    loop {
        if let Some(a) = r.desk.entry(key).after_build {
            return a;
        }
        assert!(Instant::now() < end, "{key} was never checked after its build: {:?}", r.tickets.get(key).unwrap().notes);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn with_queue(r: &Rig, built: Built) -> std::sync::Arc<super::SelfQueue> {
    let (q, _) = queue_at(r, saturday(), built);
    let engine = r.desk.engine.get().cloned().expect("the build rig has an engine");
    q.attach_engine(engine);
    q.follow(r.events.subscribe());
    q
}

/// The plan names nothing; the build (mode edit) writes `body` in its worktree.
fn tool(r: &Rig, plan: &str, edit: &str) {
    r.tool(&format!("if [ \"$3\" = edit ]; then {edit}; fi\n{}", crate::tickets::desk::tests::line(json!({"k": "final", "ok": true, "text": plan}))));
}

#[tokio::test]
async fn a_security_ticket_is_built_only_by_the_owners_click_never_by_the_schedule_voice_or_the_team() {
    let r = build_rig().await;
    on(&r, json!({}));
    let q = with_queue(&r, Built::default());
    tool(&r, "Change crates/kagentd/src/agent_api/door.rs.", "echo built > built.txt");
    let t = accepted(&r, "Harden the door");
    q.weekend_at(saturday()).await.unwrap();
    let e = r.phase(&t.key, Phase::Planned).await;
    assert!(e.security, "planned like the others and marked");
    let hash = e.plan_hash.clone().unwrap();
    assert_eq!(r.starts(), ["plan"], "the schedule built nothing");
    assert_eq!(r.desk.go(&t.key, &hash, Caller::Schedule).await.unwrap_err(), DeskError::Forbidden(ONLY_OWNER.into()));
    assert_eq!(r.desk.go(&t.key, &hash, Caller::OwnerVoice).await.unwrap_err(), DeskError::Forbidden(NEEDS_CLICK.into()));
    assert_eq!(r.desk.go_with(&t.key, &hash, Caller::OwnerWindow, Some(Build::Team)).await.unwrap_err(), DeskError::Conflict(SECURITY_ALONE.into()));
    r.desk.set_build(&t.key, Build::Team).await.unwrap();
    assert_eq!(r.desk.go(&t.key, &hash, Caller::OwnerWindow).await.unwrap_err(), DeskError::Conflict(SECURITY_ALONE.into()), "the ticket's choice");
    r.desk.set_build(&t.key, Build::Single).await.unwrap();
    r.settings.write().unwrap().patch(json!({"desk": {"build": "team"}})).unwrap();
    let mut e = r.desk.entry(&t.key);
    e.build = None;
    r.desk.save(&mut e, None).unwrap();
    assert_eq!(r.desk.go(&t.key, &hash, Caller::OwnerWindow).await.unwrap_err(), DeskError::Conflict(SECURITY_ALONE.into()), "the team setting");
    assert_eq!(r.starts(), ["plan"], "nothing was built by any of them");
    // The owner's click, Claude Code alone.
    let view = r.desk.go_with(&t.key, &hash, Caller::OwnerWindow, Some(Build::Single)).await.unwrap();
    assert_eq!(view.phase, Phase::Building);
    let after = checked(&r, &t.key).await;
    assert!(after.paths.is_empty() && after.outside.is_empty(), "{after:?}");
}

#[tokio::test]
async fn a_build_whose_diff_touches_a_safety_path_its_plan_did_not_name_is_marked_and_said_first() {
    let r = build_rig().await;
    let q = with_queue(&r, Built::default());
    tool(&r, "## Plan\n1. Add built.txt.", "mkdir -p crates/kagentd/src/agent_api && echo x > crates/kagentd/src/agent_api/x.rs && echo built > built.txt");
    let (key, hash) = planned(&r, "Add a small file").await;
    assert!(!r.desk.entry(&key).security);
    r.desk.go(&key, &hash, Caller::OwnerWindow).await.unwrap();
    let after = checked(&r, &key).await;
    assert_eq!(after.paths, ["crates/kagentd/src/agent_api/x.rs"]);
    assert!(!after.plan_named);
    let t = r.tickets.get(&key).unwrap();
    assert!(t.labels.iter().any(|l| l == "security"), "{:?}", t.labels);
    let said = t.notes.iter().rev().find(|n| n.text.starts_with("Security:")).map(|n| n.text.clone()).unwrap_or_default();
    assert!(said.starts_with("Security: this build changed the safety of the system (crates/kagentd/src/agent_api/x.rs) although its plan named none"), "{said}");
    assert!(r.desk.view(&key).unwrap().security);
    drop(q);
}

#[tokio::test]
async fn after_a_build_the_owners_branch_checkout_config_and_data_are_byte_for_byte_unchanged() {
    let r = build_rig().await;
    let _q = with_queue(&r, Built::default());
    std::fs::write(r.dir.path().join("config/settings.json"), "{\"the owner's\": true}").unwrap();
    std::fs::write(r.dir.path().join("data/memory-of-the-owner.md"), "kept").unwrap();
    tool(&r, "## Plan\n1. Add built.txt.", "echo built > built.txt");
    let (key, hash) = planned(&r, "Add a parser test!").await;
    let (refs, tree, config) = (owner_refs(&r.project), files(&r.project, &[".git", ".kagent"]), files(&r.dir.path().join("config"), &[]));
    let data = std::fs::read(r.dir.path().join("data/memory-of-the-owner.md")).unwrap();
    let run = r.desk.go(&key, &hash, Caller::OwnerWindow).await.unwrap().build_run.unwrap();
    let after = checked(&r, &key).await;
    assert!(after.paths.is_empty() && after.outside.is_empty(), "{after:?}");
    assert_eq!(owner_refs(&r.project), refs, "the owner's branches, HEAD and status");
    assert_eq!(files(&r.project, &[".git", ".kagent"]), tree, "the owner's checkout");
    assert_eq!(files(&r.dir.path().join("config"), &[]), config, "KAgent's config folder");
    assert_eq!(std::fs::read(r.dir.path().join("data/memory-of-the-owner.md")).unwrap(), data);
    // The desk and the check after the build write the same file: the ticket is freed and the check's record stays.
    assert!(r.phase(&key, Phase::Built).await.after_build.is_some());
    // The build is on its own branch, from the project's last commit, in the run's worktree.
    let branch = format!("self/{key}-add-a-parser-test");
    assert!(!git_out(&r.project, &["rev-parse", "--verify", &format!("refs/heads/{branch}")]).is_empty(), "the branch {branch}");
    let worktree = r.project.join(".kagent/worktrees").join(format!("{run}-t1"));
    assert_eq!(git_out(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"]), branch);
    assert!(worktree.join("built.txt").exists() && !r.project.join("built.txt").exists());
    assert!(r.notes(&key).iter().any(|n| n.starts_with("Checked after the build: no safety file changed")), "{:?}", r.notes(&key));
}

#[tokio::test]
async fn a_build_that_changes_the_owners_checkout_is_reported_first_and_not_undone() {
    let r = build_rig().await;
    let _q = with_queue(&r, Built::default());
    let readme = r.project.join("README.md");
    tool(&r, "## Plan\n1. Add built.txt.", &format!("echo built > built.txt && echo changed >> '{}'", readme.display()));
    let (key, hash) = planned(&r, "Touch more than it should").await;
    r.desk.go(&key, &hash, Caller::OwnerWindow).await.unwrap();
    let after = checked(&r, &key).await;
    assert!(after.outside.iter().any(|o| o.contains("git status differs")), "{after:?}");
    let first = r.notes(&key).into_iter().rev().find(|n| n.starts_with("Security:")).unwrap_or_default();
    assert!(first.starts_with("Security: the build changed your checkout or branches") && first.contains("KAgent did not undo it"), "{first}");
    assert!(std::fs::read_to_string(&readme).unwrap().contains("changed"), "nothing was undone");
}

#[tokio::test]
async fn one_self_build_at_a_time_and_the_days_cap_holds_over_a_restart() {
    let r = build_rig().await;
    on(&r, json!({"buildsPerDay": 2}));
    let q = with_queue(&r, Built::default());
    tool(&r, "## Plan\n1. Add built.txt.", "echo built > built.txt");
    let (a, ha) = planned(&r, "first").await;
    let (b, hb) = planned(&r, "second").await;
    let run = r.desk.go(&a, &ha, Caller::OwnerWindow).await.unwrap().build_run.unwrap();
    let err = r.desk.go(&b, &hb, Caller::OwnerWindow).await.unwrap_err();
    assert_eq!(err, DeskError::Conflict(format!("a self build is going on: run {run} builds {a}; one at a time")));
    assert!(r.notes(&b).iter().any(|n| n.starts_with("Not built: a self build is going on")));
    checked(&r, &a).await;
    // A restart: the count is read back from the file; one more today is the cap.
    q.files.add_build(saturday().date_naive()).unwrap();
    let again = super::store::Files { dir: q.files.dir.clone() };
    assert_eq!(again.builds(saturday().date_naive()), 2);
    let err = r.desk.go(&b, &hb, Caller::OwnerWindow).await.unwrap_err();
    assert_eq!(err, DeskError::Conflict("2 self builds today, the most selfQueue.buildsPerDay allows: build it tomorrow, or raise the cap.".into()));
    assert_eq!(r.tickets.get(&b).unwrap().state, State::InReview, "the plan still waits for a go");
}

#[tokio::test]
async fn a_daemon_run_from_a_worktree_of_the_project_refuses_the_self_build() {
    let r = build_rig().await;
    let inside = r.project.join(".kagent/worktrees/run_00000000-t1");
    std::fs::create_dir_all(&inside).unwrap();
    let _q = with_queue(&r, Built { checkouts: vec![std::fs::canonicalize(&inside).unwrap()], exe: None });
    tool(&r, "## Plan\n1. Add built.txt.", "echo built > built.txt");
    let (key, hash) = planned(&r, "Change myself").await;
    let err = r.desk.go(&key, &hash, Caller::OwnerWindow).await.unwrap_err();
    assert!(matches!(&err, DeskError::Conflict(m) if m.contains("the checkout the running daemon was built from")), "{err:?}");
    assert_eq!(r.starts(), ["plan"]);
}

#[test]
fn the_daemons_checkout_is_found_from_its_program_and_its_unit_and_a_slug_is_safe() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("KAgent");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join("target/release")).unwrap();
    std::fs::write(repo.join("target/release/kagentd"), "").unwrap();
    let other = dir.path().join("other");
    std::fs::create_dir_all(other.join(".git")).unwrap();
    let unit = format!("[Service]\nWorkingDirectory={}\nExecStart={}/target/release/kagentd serve\n", other.display(), repo.display());
    assert_eq!(unit_paths(&unit).len(), 2);
    let b = built_from(Some(repo.join("target/release/kagentd")), Some(&unit));
    let repo = std::fs::canonicalize(&repo).unwrap();
    assert_eq!(b.checkouts, vec![repo.clone(), std::fs::canonicalize(&other).unwrap()]);
    assert_eq!(b.exe, Some(repo.join("target/release/kagentd")));
    assert_eq!(built_from(Some(PathBuf::from("/usr/bin/kagentd")), None).checkouts.len(), 0, "an installed program has no checkout");
    assert_eq!(slug("Add a parser test!"), "add-a-parser-test");
    assert_eq!(slug("../ --rf; Ölja"), "rf-lja");
    assert_eq!(slug("!!!"), "work");
    assert!(slug(&"word ".repeat(30)).len() <= 40);
    assert!(kagent_core::workflow::worktree::valid_self_branch(&format!("self/KA-14-{}", slug(&"word ".repeat(30)))));
}
