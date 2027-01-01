//! The merge check (workflows.md section 20) in temporary repositories made here: clean and conflicting pairs, ancestors, the
//! project's head, hostile file names, a merge driver and a filter that must not run, nothing changed, the limits, the cache.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use chrono::Utc;

use super::conflict::*;

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").arg("-C").arg(dir).args(["-c", "user.email=t@example.test", "-c", "user.name=T", "-c", "core.hooksPath=/dev/null"]).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A repository on `main` with `f.txt` (three lines) and `g.txt`.
fn repo() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("p");
    std::fs::create_dir(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("f.txt"), "a\nb\nc\n").unwrap();
    std::fs::write(dir.join("g.txt"), "x\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "base"]);
    (tmp, dir)
}

/// A branch `name` from `from` with one commit writing `files`; the project goes back to `main`.
fn branch(dir: &Path, name: &str, from: &str, files: &[(&str, &str)]) -> String {
    git(dir, &["checkout", "-q", "-b", name, from]);
    for (f, text) in files {
        std::fs::write(dir.join(f), text).unwrap();
    }
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", name]);
    let sha = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["checkout", "-q", "main"]);
    sha
}

fn b(task: &str, top: bool) -> Branch {
    Branch { task: task.into(), branch: format!("kagent/run_0000000a/{}", task.to_lowercase()), top }
}

fn run_check(dir: &Path, branches: &[Branch]) -> Conflicts {
    check(dir.to_str().unwrap(), branches, None, &Conflicts::default(), &Limits::default(), Utc::now())
}

fn pair<'a>(c: &'a Conflicts, a: &str, b: &str) -> Option<&'a Pair> {
    c.pairs.iter().find(|p| p.a == a && p.b == b)
}

/// Everything a merge could have changed: the status, every ref, HEAD, the index file's bytes.
fn snapshot(dir: &Path) -> (String, String, String, Vec<u8>) {
    (git(dir, &["status", "--porcelain", "--untracked-files=all"]), git(dir, &["for-each-ref", "--format=%(objectname) %(refname)"]), std::fs::read_to_string(dir.join(".git/HEAD")).unwrap(), std::fs::read(dir.join(".git/index")).unwrap())
}

/// A fake git: a shell script KAgent's git function starts as `/bin/sh <script>`, never executed itself (no "Text file busy").
fn fake(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("fake-git");
    std::fs::write(&path, format!("{body}\n")).unwrap();
    path
}

/// Three sibling branches from the base: t1 and t2 change the same line of f.txt, t3 changes g.txt.
fn siblings(dir: &Path) {
    branch(dir, "kagent/run_0000000a/t1", "main", &[("f.txt", "a\nONE\nc\n"), ("only1.txt", "1\n")]);
    branch(dir, "kagent/run_0000000a/t2", "main", &[("f.txt", "a\nTWO\nc\n")]);
    branch(dir, "kagent/run_0000000a/t3", "main", &[("g.txt", "y\n")]);
}

#[test]
fn a_clean_pair_and_a_conflicting_one_with_its_exact_paths_and_nothing_in_the_repository_changes() {
    if super::needs_git::older_than(2, 38) {
        return;
    }
    let (_tmp, dir) = repo();
    siblings(&dir);
    std::fs::write(dir.join("untracked.txt"), "mine\n").unwrap();
    std::fs::write(dir.join("g.txt"), "changed by the owner\n").unwrap();
    let before = snapshot(&dir);
    let c = run_check(&dir, &[b("T1", true), b("T2", true), b("T3", true)]);
    assert_eq!(snapshot(&dir), before, "the working tree, the index, HEAD and every ref are as they were");
    assert_eq!(c.note, "");
    let p = pair(&c, "T1", "T2").unwrap();
    assert_eq!((p.outcome, p.files.as_slice(), p.file_count, p.b_kind.as_str()), (Outcome::Conflicts, ["f.txt".to_string()].as_slice(), 1, "task"));
    assert_eq!(p.a_sha, git(&dir, &["rev-parse", "kagent/run_0000000a/t1"]));
    assert_eq!(pair(&c, "T1", "T3").map(|p| p.outcome), Some(Outcome::Clean));
    assert_eq!(pair(&c, "T2", "T3").map(|p| p.outcome), Some(Outcome::Clean));
    assert_eq!(c.pairs.len(), 3, "the project's head did not move: no head pairs");
}

#[test]
fn ancestors_and_equal_tips_are_not_paired_and_a_top_branch_meets_a_moved_project_head() {
    if super::needs_git::older_than(2, 38) {
        return;
    }
    let (_tmp, dir) = repo();
    let t1 = branch(&dir, "kagent/run_0000000a/t1", "main", &[("f.txt", "a\nONE\nc\n")]);
    branch(&dir, "kagent/run_0000000a/t2", &t1, &[("h.txt", "h\n")]);
    git(&dir, &["branch", "kagent/run_0000000a/t3", "main"]);
    let c = run_check(&dir, &[b("T1", false), b("T2", true), b("T3", true)]);
    assert!(c.pairs.is_empty(), "T2 holds T1, T3 is the base itself: {c:?}");
    // The owner commits on main: the top branch T2 is checked against it, T1 (not a top) is not.
    git(&dir, &["commit", "-q", "-am", "owner", "--allow-empty"]);
    std::fs::write(dir.join("f.txt"), "a\nMAIN\nc\n").unwrap();
    git(&dir, &["commit", "-q", "-am", "owner's change"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let c = run_check(&dir, &[b("T1", false), b("T2", true)]);
    assert_eq!(c.pairs.len(), 1, "{c:?}");
    let p = &c.pairs[0];
    assert_eq!((p.a.as_str(), p.b.as_str(), p.b_kind.as_str(), p.b_sha.as_str(), p.outcome, p.files.as_slice()), ("T2", "main", "project", head.as_str(), Outcome::Conflicts, ["f.txt".to_string()].as_slice()));
}

#[test]
fn hostile_file_names_stay_one_entry_each_and_are_escaped() {
    if super::needs_git::older_than(2, 38) {
        return;
    }
    let (_tmp, dir) = repo();
    let names = ["we\nird -\"..txt", "-rf", "..x", "a\\b", "x, y", "t\u{1b}[31mred"];
    let one: Vec<(&str, &str)> = names.iter().map(|n| (*n, "one\n")).collect();
    let two: Vec<(&str, &str)> = names.iter().map(|n| (*n, "two\n")).collect();
    branch(&dir, "kagent/run_0000000a/t1", "main", &one);
    branch(&dir, "kagent/run_0000000a/t2", "main", &two);
    let c = run_check(&dir, &[b("T1", true), b("T2", true)]);
    let p = pair(&c, "T1", "T2").unwrap();
    assert_eq!((p.outcome, p.file_count), (Outcome::Conflicts, 6), "{p:?}");
    let mut files = p.files.clone();
    files.sort();
    let mut want = vec!["we\\nird -\\\"..txt", "-rf", "..x", "a\\\\b", "x, y", "t\\u{1b}[31mred"];
    want.sort();
    assert_eq!(files, want);
    assert!(p.files.iter().all(|f| !f.chars().any(char::is_control)));
}

#[test]
fn the_parse_of_merge_tree_output_takes_nul_ended_paths_only() {
    let (files, n) = conflicted("d2d3a4c79abf14162cec642a8c77b84b3146d529\0f.txt\0we\nird\0f.txt\0");
    assert_eq!((files, n), (vec!["f.txt".to_string(), "we\\nird".to_string()], 2));
    assert_eq!(conflicted("d2d3a4c79abf14162cec642a8c77b84b3146d529\0"), (Vec::new(), 0));
    let many: String = (0..30).map(|i| format!("f{i}\0")).collect();
    let (files, n) = conflicted(&format!("tree\0{many}"));
    assert_eq!((files.len(), n), (MAX_FILES, 30));
}

#[test]
fn a_configured_merge_driver_refuses_the_check_and_never_runs() {
    if super::needs_git::older_than(2, 38) {
        return;
    }
    let (tmp, dir) = repo();
    siblings(&dir);
    let mark = tmp.path().join("driver-ran");
    git(&dir, &["config", "merge.evil.driver", &format!("touch '{}'; false", mark.display())]);
    std::fs::write(dir.join(".git/info/attributes"), "* merge=evil\n").unwrap();
    let before = snapshot(&dir);
    let c = run_check(&dir, &[b("T1", true), b("T2", true)]);
    assert_eq!((c.note.as_str(), c.pairs.len()), (DRIVER_REFUSED, 0));
    assert!(!mark.exists(), "the driver did not run");
    assert_eq!(snapshot(&dir), before);
    // Named by `merge.default` only, with no attribute: refused the same way.
    std::fs::remove_file(dir.join(".git/info/attributes")).unwrap();
    git(&dir, &["config", "merge.default", "evil"]);
    assert_eq!(run_check(&dir, &[b("T1", true), b("T2", true)]).note, DRIVER_REFUSED);
    assert!(!mark.exists());
    // The proof that the refusal matters: git itself, called without KAgent's check, runs the driver in this merge.
    let (t1, t2) = (git(&dir, &["rev-parse", "kagent/run_0000000a/t1"]), git(&dir, &["rev-parse", "kagent/run_0000000a/t2"]));
    let _ = Command::new("git").arg("-C").arg(&dir).args(["merge-tree", "--write-tree", "--name-only", &t1, &t2]).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(mark.exists(), "the driver is a program that a merge runs");
}

#[test]
fn a_clean_filter_does_not_run_even_when_the_repository_asks_for_renormalize() {
    if super::needs_git::older_than(2, 38) {
        return;
    }
    let (tmp, dir) = repo();
    siblings(&dir);
    let mark = tmp.path().join("filter-ran");
    git(&dir, &["config", "filter.ev.clean", &format!("touch '{}'; cat", mark.display())]);
    git(&dir, &["config", "merge.renormalize", "true"]);
    std::fs::write(dir.join(".git/info/attributes"), "*.txt filter=ev\n").unwrap();
    let c = run_check(&dir, &[b("T1", true), b("T2", true)]);
    assert_eq!(pair(&c, "T1", "T2").map(|p| p.outcome), Some(Outcome::Conflicts));
    assert!(!mark.exists(), "renormalize is off for KAgent's call");
    let (t1, t2) = (git(&dir, &["rev-parse", "kagent/run_0000000a/t1"]), git(&dir, &["rev-parse", "kagent/run_0000000a/t2"]));
    let _ = Command::new("git").arg("-C").arg(&dir).args(["merge-tree", "--write-tree", "--name-only", &t1, &t2]).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(mark.exists(), "with the repository's own setting the filter would have run");
}

#[test]
fn more_pairs_than_the_limit_are_said_not_checked() {
    if super::needs_git::older_than(2, 38) {
        return;
    }
    let (_tmp, dir) = repo();
    for n in 1..=4 {
        branch(&dir, &format!("kagent/run_0000000a/t{n}"), "main", &[(&format!("n{n}.txt"), "x\n")]);
    }
    let lim = Limits { max_pairs: 2, ..Limits::default() };
    let all = [b("T1", true), b("T2", true), b("T3", true), b("T4", true)];
    let c = check(dir.to_str().unwrap(), &all, None, &Conflicts::default(), &lim, Utc::now());
    assert_eq!(c.pairs.len(), 6);
    assert_eq!(c.pairs.iter().filter(|p| p.outcome == Outcome::Clean).count(), 2);
    assert!(c.pairs[2..].iter().all(|p| p.outcome == Outcome::NotChecked && p.why == "more than 2 pairs"), "{c:?}");
}

/// The sleeper the slow fake git becomes. Dropped (also when an assertion fails), it kills that one process if it still runs: the pid
/// from the fake's own file, and only when `/proc/<pid>/cmdline` is still exactly the sleep this test started (a pid is reused).
struct Sleeper(std::path::PathBuf);

const SLEEP: &str = "31";

impl Drop for Sleeper {
    fn drop(&mut self) {
        let Some(pid) = std::fs::read_to_string(&self.0).ok().map(|p| p.trim().to_string()).filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) else { return };
        if std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| c == format!("sleep\0{SLEEP}\0").as_bytes()) {
            let _ = crate::footprint::std_command("kill").args(["-KILL", &pid]).status();
        }
    }
}

#[test]
fn a_slow_git_is_stopped_at_the_time_limit_and_a_pass_stops_starting_calls() {
    let (tmp, dir) = repo();
    siblings(&dir);
    // The fake answers every read through the real git and on merge-tree writes its pid and blocks (`exec`, so the stopped process is
    // the sleeper). Nothing depends on how fast the machine is: the call can only end by its limit (300 ms), far below the sleep
    // (31 s) and the pass limit (10 min); the proof is the outcome and the gone process, not a stopwatch. A broken limit cannot hang
    // the run or leave the sleep behind: the guard kills it.
    let pid_file = tmp.path().join("sleeper");
    let _sleeper = Sleeper(pid_file.clone());
    let slow = fake(tmp.path(), &format!("case \" $* \" in *\" merge-tree \"*) echo $$ > '{}'; exec sleep {SLEEP};; esac\nexec git \"$@\"", pid_file.display()));
    let lim = Limits { call: Duration::from_millis(300), pass: Duration::from_secs(600), program: Some(slow), ..Limits::default() };
    let c = check(dir.to_str().unwrap(), &[b("T1", true), b("T2", true)], None, &Conflicts::default(), &lim, Utc::now());
    let p = pair(&c, "T1", "T2").unwrap();
    assert_eq!((p.outcome, p.why.as_str()), (Outcome::NotChecked, "git took longer than 1 s"));
    // Under load the limit can end the shell before it wrote its pid: then there is no sleeper to look for.
    if let Ok(pid) = std::fs::read_to_string(&pid_file) {
        assert!(!Path::new(&format!("/proc/{}", pid.trim())).exists(), "the sleeper was killed and reaped, not left running");
    }
    let lim = Limits { pass: Duration::ZERO, ..Limits::default() };
    let c = check(dir.to_str().unwrap(), &[b("T1", true), b("T2", true)], None, &Conflicts::default(), &lim, Utc::now());
    assert_eq!(pair(&c, "T1", "T2").map(|p| p.why.as_str()), Some("the check ran out of time"));
}

#[test]
fn a_git_without_write_tree_is_said_too_old_and_nothing_else_is_tried() {
    let (tmp, dir) = repo();
    siblings(&dir);
    let calls = tmp.path().join("calls");
    let old = fake(tmp.path(), &format!("echo \"$*\" >> '{}'\ncase \" $* \" in *\" merge-tree \"*) echo \"error: unknown option \\`write-tree'\" >&2; exit 129;; esac\nexec git \"$@\"", calls.display()));
    let lim = Limits { program: Some(old), ..Limits::default() };
    let c = check(dir.to_str().unwrap(), &[b("T1", true), b("T2", true), b("T3", true)], None, &Conflicts::default(), &lim, Utc::now());
    assert_eq!((c.note.as_str(), c.pairs.len()), (TOO_OLD, 0));
    let log = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(log.matches("merge-tree").count(), 1, "one try, no fallback: {log}");
    assert!(!log.contains("read-tree") && !log.contains(" merge ") && !log.contains("checkout"));
}

#[test]
fn the_same_commit_ids_reuse_the_last_result_and_one_task_rechecks_only_its_pairs() {
    if super::needs_git::older_than(2, 38) {
        return;
    }
    let (tmp, dir) = repo();
    siblings(&dir);
    let all = [b("T1", true), b("T2", true), b("T3", true)];
    let first = run_check(&dir, &all);
    // A git that would fail every merge-tree: the cache answers, so it is never asked.
    let mark = tmp.path().join("merge-tree-ran");
    let failing = fake(tmp.path(), &format!("case \" $* \" in *\" merge-tree \"*) touch '{}'; exit 2;; esac\nexec git \"$@\"", mark.display()));
    let lim = Limits { program: Some(failing.clone()), ..Limits::default() };
    let again = check(dir.to_str().unwrap(), &all, None, &first, &lim, Utc::now());
    assert_eq!(again.pairs, first.pairs);
    assert!(!mark.exists(), "no merge-tree call for known ids");
    // T3 moves on: only its pairs are checked again; the T1/T2 pair is kept as it was, even a marked one.
    let mut marked = first.clone();
    marked.pairs.iter_mut().filter(|p| p.a == "T1" && p.b == "T2").for_each(|p| p.why = "kept".into());
    git(&dir, &["checkout", "-q", "kagent/run_0000000a/t3"]);
    std::fs::write(dir.join("f.txt"), "a\nTHREE\nc\n").unwrap();
    git(&dir, &["commit", "-q", "-am", "t3 again"]);
    git(&dir, &["checkout", "-q", "main"]);
    let c = check(dir.to_str().unwrap(), &all, Some("T3"), &marked, &Limits::default(), Utc::now());
    assert_eq!(pair(&c, "T1", "T2").map(|p| p.why.as_str()), Some("kept"));
    assert_eq!(pair(&c, "T1", "T3").map(|p| p.outcome), Some(Outcome::Conflicts));
    assert_eq!(pair(&c, "T2", "T3").map(|p| p.outcome), Some(Outcome::Conflicts));
    // A failed call is not cached: it is tried again.
    let lim = Limits { program: Some(failing), ..Limits::default() };
    let failed = check(dir.to_str().unwrap(), &all, None, &Conflicts::default(), &lim, Utc::now());
    assert!(failed.pairs.iter().all(|p| p.outcome == Outcome::NotChecked && p.why.starts_with("git merge-tree failed")), "{failed:?}");
    let _ = std::fs::remove_file(&mark);
    let retried = check(dir.to_str().unwrap(), &all, None, &failed, &Limits::default(), Utc::now());
    assert_eq!(pair(&retried, "T1", "T2").map(|p| p.outcome), Some(Outcome::Conflicts));
}

#[test]
fn a_folder_that_is_no_repository_is_said_not_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let c = run_check(tmp.path(), &[b("T1", true), b("T2", true)]);
    assert!(c.note.starts_with("not checked: the project is not a git repository"), "{c:?}");
}
