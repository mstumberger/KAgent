//! The one place the workflow engine runs git (workflows.md section 13.8, security work): a fixed list of subcommands, arguments
//! as separate argv entries (never a shell), the project's hooks switched off, and refusals before anything starts for every call
//! that could lose work or leave the project: no push, merge, rebase, reset, clean, checkout, branch, stash or tag, no `--force`,
//! no `-D`, no `--hard`, `worktree remove` never forced. One read-only `merge-tree` form computes a merge in memory (section 20.1); the
//! join of a team adds one `commit-tree` and one `update-ref` form on the run's own branch, with full ids (section 26.8).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Every subcommand the engine may run. Nothing else is started.
pub const ALLOWED: [&str; 14] = ["rev-parse", "status", "worktree", "add", "commit", "diff", "log", "rev-list", "merge-base", "config", "check-ignore", "merge-tree", "commit-tree", "update-ref"];
/// The one pattern `config --get-regexp` may read: a configured merge driver is a program (workflows.md section 20.2).
pub const DRIVER_PATTERN: &str = r"^merge\..*\.driver$";
/// The other pattern `config --get-regexp` may read: a filter is a program that `add` and a checkout run (coders.md section 8.2).
pub const FILTER_PATTERN: &str = r"^(filter\..*\.(clean|smudge|process)|lfs\.extension\..*\.(clean|smudge))$";
/// The third: an include that switches on by branch would apply on a run's branch and not where KAgent checked (section 8.2).
pub const INCLUDE_PATTERN: &str = r"^includeif\.onbranch:";
/// The fixed flags of the one `merge-tree` form, in this order (section 20.1).
pub const MERGE_TREE_FLAGS: [&str; 4] = ["--write-tree", "--name-only", "-z", "--no-messages"];
/// Flags that are refused in any call, whatever the subcommand: they discard or overwrite.
const FORBIDDEN: [&str; 6] = ["--force", "-f", "--hard", "-D", "--delete", "--no-preserve-root"];
pub const TIMEOUT: Duration = Duration::from_secs(120);
const MAX_OUTPUT: usize = 4_000_000;

pub struct Git {
    dir: PathBuf,
    identity: bool,
    timeout: Duration,
    /// A fake git (a shell script, started as `/bin/sh <script>`) in tests of the time limit and of an old git; never `PATH`, which
    /// other tests share.
    #[cfg(test)]
    program: Option<PathBuf>,
}

/// What git printed.
#[derive(Debug)]
pub struct Out {
    pub success: bool,
    /// The exit code; none when a signal ended git.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Why a call is refused before it starts, or `None`.
pub fn refusal(sub: &str, args: &[&str]) -> Option<String> {
    if !ALLOWED.contains(&sub) {
        return Some(format!("git {sub} is not one of the commands KAgent runs on a project"));
    }
    if let Some(bad) = args.iter().find(|a| FORBIDDEN.contains(a) || a.starts_with("--force")) {
        return Some(format!("git {sub} {bad} is refused: it could discard work"));
    }
    if args.iter().any(|a| a.contains('\0')) {
        return Some("an argument holds a NUL".into());
    }
    match (sub, args.first().copied()) {
        ("worktree", Some("add" | "list" | "remove")) => None,
        ("worktree", other) => Some(format!("git worktree {} is not one of the commands KAgent runs (add, list, remove)", other.unwrap_or(""))),
        ("config", Some("--get")) => None,
        ("config", Some("--get-regexp")) if [DRIVER_PATTERN, FILTER_PATTERN, INCLUDE_PATTERN].iter().any(|p| args == ["--get-regexp", p]) => None,
        ("config", _) => Some("git config is only read (--get, or --get-regexp of the merge drivers, the filters or the includes by branch)".into()),
        ("merge-tree", _) if merge_tree_ok(args) => None,
        ("merge-tree", _) => Some("git merge-tree is run only as `--write-tree --name-only -z --no-messages [--merge-base=<id>] <id> <id>` with full commit ids".into()),
        // The join of a team (workflows.md section 26.8): one form each, full ids, the run's own branch and KAgent's own message.
        ("commit-tree", _) if commit_tree_ok(args) => None,
        ("commit-tree", _) => Some("git commit-tree is run only as `<tree id> -p <id> -p <id> -m \"KAgent: run <run> joins t<N>\"`".into()),
        ("update-ref", _) if update_ref_ok(args) || coder_drop_ok(args) => None,
        ("update-ref", _) => Some("git update-ref is run only as `--no-deref refs/heads/kagent/<run>/joined <new id> <old id>` or `-d refs/heads/kagent/coder/<tag> <id>`".into()),
        _ => None,
    }
}

/// A full commit id: 40 (SHA-1) or 64 (SHA-256) lowercase hex characters. A name, `HEAD` or an abbreviation is not one.
pub fn is_commit_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `run_` and 8 lowercase hex characters: a run id as the engine makes it.
fn is_run_id(s: &str) -> bool {
    s.strip_prefix("run_").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// `commit-tree <tree> -p <id> -p <id> -m "KAgent: run <run> joins t<N>"`, exactly (workflows.md section 26.8).
fn commit_tree_ok(args: &[&str]) -> bool {
    let [tree, "-p", a, "-p", b, "-m", msg] = args else { return false };
    let joins = msg.strip_prefix("KAgent: run ").and_then(|r| r.split_once(" joins t")).is_some_and(|(run, n)| is_run_id(run) && (1..=2).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit()));
    is_commit_id(tree) && is_commit_id(a) && is_commit_id(b) && joins
}

/// `update-ref --no-deref refs/heads/kagent/<run>/joined <new id> <old id or zeros>`, exactly (workflows.md section 26.8).
fn update_ref_ok(args: &[&str]) -> bool {
    let ["--no-deref", name, new, old] = args else { return false };
    let ours = name.strip_prefix("refs/heads/kagent/").and_then(|r| r.strip_suffix("/joined")).is_some_and(is_run_id);
    let zero = matches!(old.len(), 40 | 64) && old.bytes().all(|b| b == b'0');
    ours && is_commit_id(new) && !new.bytes().all(|b| b == b'0') && (is_commit_id(old) || zero) && (old.len() == new.len())
}

/// `update-ref -d refs/heads/kagent/coder/<tag> <full id>`: the branch of a coder run that left nothing, deleted only while it is
/// still at that id (coders.md section 8.2).
fn coder_drop_ok(args: &[&str]) -> bool {
    let ["-d", name, old] = args else { return false };
    name.strip_prefix("refs/heads/kagent/coder/").is_some_and(super::coder_tree::valid_tag) && is_commit_id(old)
}

/// The one `merge-tree` form of section 20.1, exactly: the fixed flags in order, an optional `--merge-base=<id>`, two ids.
fn merge_tree_ok(args: &[&str]) -> bool {
    if args.len() < MERGE_TREE_FLAGS.len() || args[..MERGE_TREE_FLAGS.len()] != MERGE_TREE_FLAGS {
        return false;
    }
    match &args[MERGE_TREE_FLAGS.len()..] {
        [a, b] => is_commit_id(a) && is_commit_id(b),
        [base, a, b] => base.strip_prefix("--merge-base=").is_some_and(is_commit_id) && is_commit_id(a) && is_commit_id(b),
        _ => false,
    }
}

impl Git {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            identity: false,
            timeout: TIMEOUT,
            #[cfg(test)]
            program: None,
        }
    }

    /// Calls of this handle are stopped after `limit` (the merge check's 20 s, section 20.3) instead of 120 s.
    pub fn with_timeout(mut self, limit: Duration) -> Self {
        self.timeout = limit;
        self
    }

    #[cfg(test)]
    pub fn with_program(mut self, program: impl Into<PathBuf>) -> Self {
        self.program = Some(program.into());
        self
    }

    /// A test's fake git, or none: `git` from `PATH`.
    #[cfg(test)]
    fn program(&self) -> Option<&Path> {
        self.program.as_deref()
    }

    #[cfg(not(test))]
    fn program(&self) -> Option<&Path> {
        None
    }

    /// A commit of this handle is made as `KAgent <kagent@localhost>` (the repository has no identity of its own).
    pub fn with_identity(mut self) -> Self {
        self.identity = true;
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Run `git <sub> <args>` in the folder. `Err` when refused or git could not run; a git that failed is `Ok` with
    /// `success == false`.
    pub fn run(&self, sub: &str, args: &[&str]) -> Result<Out, String> {
        if let Some(why) = refusal(sub, args) {
            return Err(why);
        }
        // The one hardened way (crate::gitsafe): the worktree's git folder checked before each call, hooks, fsmonitor, submodules,
        // external diff and text conversion off, the variables that move git elsewhere removed (workflows.md section 29.9).
        let mut pre: Vec<&str> = if self.identity { vec!["-c", "user.name=KAgent", "-c", "user.email=kagent@localhost"] } else { vec![] };
        // A merge in memory runs no clean filter (renormalize off wins over the configuration) and fetches nothing (section 20.2).
        if sub == "merge-tree" {
            pre.extend(["-c", "merge.renormalize=false"]);
        }
        let mut cmd = crate::gitsafe::command_with(self.program(), &self.dir, &pre, sub, args)?;
        cmd.env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // A new worktree of a repository with Git LFS gets pointers: no download, no program of LFS's smudge (section 13.8).
        if sub == "worktree" {
            cmd.env("GIT_LFS_SKIP_SMUDGE", "1");
        }
        let mut child = cmd.spawn().map_err(|e| format!("git could not run: {e}"))?;
        let (mut so, mut se) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
        let read = |r: &mut dyn Read| {
            let mut buf = Vec::new();
            let _ = r.take(MAX_OUTPUT as u64).read_to_end(&mut buf);
            buf
        };
        let (out, err, status) = std::thread::scope(|scope| {
            let a = scope.spawn(|| read(&mut so));
            let b = scope.spawn(|| read(&mut se));
            let deadline = Instant::now() + self.timeout;
            let status = loop {
                match child.try_wait() {
                    Ok(Some(s)) => break Some(s),
                    Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                }
            };
            (a.join().unwrap_or_default(), b.join().unwrap_or_default(), status)
        });
        let status = status.ok_or_else(|| format!("git {sub} did not end in {} s and was stopped", self.timeout.as_secs()))?;
        Ok(Out { success: status.success(), code: status.code(), stdout: String::from_utf8_lossy(&out).to_string(), stderr: String::from_utf8_lossy(&err).trim().to_string() })
    }

    /// The trimmed output of a call that must succeed.
    pub fn ok(&self, sub: &str, args: &[&str]) -> Result<String, String> {
        let out = self.run(sub, args)?;
        if out.success { Ok(out.stdout.trim().to_string()) } else { Err(format!("git {sub} failed: {}", if out.stderr.is_empty() { out.stdout.trim() } else { &out.stderr })) }
    }

    /// Whether a call that answers by its exit code succeeded.
    pub fn yes(&self, sub: &str, args: &[&str]) -> bool {
        self.run(sub, args).is_ok_and(|o| o.success)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_listed_commands_run_and_what_could_lose_work_is_refused_before_it_starts() {
        for sub in ["push", "merge", "rebase", "reset", "clean", "checkout", "switch", "branch", "fetch", "pull", "stash", "tag", "restore", "gc", "prune", "remote", "cherry-pick", "revert", "am", "apply"] {
            assert!(refusal(sub, &[]).is_some_and(|w| w.contains("not one of the commands")), "{sub}");
        }
        for (sub, args) in [("worktree", vec!["remove", "--force", "x"]), ("worktree", vec!["remove", "-f", "x"]), ("worktree", vec!["prune"]), ("worktree", vec!["move", "a", "b"]), ("worktree", vec!["lock", "a"]), ("worktree", vec![]), ("commit", vec!["--force"]), ("diff", vec!["--hard"]), ("log", vec!["-D"]), ("add", vec!["--force-with-lease"]), ("config", vec!["user.name", "x"]), ("config", vec![]), ("status", vec!["--delete"])] {
            assert!(refusal(sub, &args).is_some(), "{sub} {args:?}");
        }
        for (sub, args) in [("worktree", vec!["add", "-b", "kagent/run_00000000/t1", "--", "/p", "abc"]), ("worktree", vec!["list", "--porcelain"]), ("worktree", vec!["remove", "/p"]), ("config", vec!["--get", "user.email"]), ("commit", vec!["--no-verify", "-m", "x"]), ("add", vec!["--all"])] {
            assert!(refusal(sub, &args).is_none(), "{sub} {args:?}");
        }
        assert!(Git::new("/tmp").run("push", &["origin"]).unwrap_err().contains("not one of the commands"));
    }

    const A: &str = "0123456789abcdef0123456789abcdef01234567";
    const B: &str = "89abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn merge_tree_runs_in_one_form_only_with_full_commit_ids() {
        let ok = |args: &[&str]| refusal("merge-tree", args).is_none();
        let long = "0123456789abcdef".repeat(4);
        assert!(ok(&["--write-tree", "--name-only", "-z", "--no-messages", A, B]));
        assert!(ok(&["--write-tree", "--name-only", "-z", "--no-messages", &format!("--merge-base={A}"), A, B]));
        assert!(ok(&["--write-tree", "--name-only", "-z", "--no-messages", &long, &long]), "a SHA-256 id");
        let flags = ["--write-tree", "--name-only", "-z", "--no-messages"];
        let with = |extra: &[&str]| -> Vec<String> { flags.iter().map(|s| s.to_string()).chain(extra.iter().map(|s| s.to_string())).collect() };
        let refused: Vec<Vec<String>> = vec![
            vec![],
            vec!["--trivial-merge".into(), A.into(), B.into(), A.into()],
            vec![A.into(), B.into(), A.into()],
            vec!["--write-tree".into(), A.into(), B.into()],
            vec!["--write-tree".into(), "--name-only".into(), A.into(), B.into()],
            vec!["--name-only".into(), "--write-tree".into(), "-z".into(), "--no-messages".into(), A.into(), B.into()],
            with(&["--stdin"]),
            with(&["--stdin", A, B]),
            with(&["-X", "theirs", A, B]),
            with(&["-Xours", A, B]),
            with(&["--strategy-option=ours", A, B]),
            with(&["--allow-unrelated-histories", A, B]),
            with(&["--messages", A, B]),
            with(&["--quiet", A, B]),
            with(&["--merge-base", A, A, B]),
            with(&["--merge-base=HEAD", A, B]),
            with(&[A, B, "--"]),
            with(&[A, B, A]),
            with(&[A]),
            with(&["HEAD", B]),
            with(&["main", "kagent/run_00000000/t1"]),
            with(&[&A[..12], B]),
            with(&[&A.to_uppercase(), B]),
            with(&[&format!("{A}0"), B]),
            with(&["-", B]),
            with(&["--force", A, B]),
        ];
        for args in refused {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            assert!(refusal("merge-tree", &args).is_some(), "{args:?}");
        }
    }

    #[test]
    fn the_join_writes_in_one_form_each_with_full_ids_on_the_runs_own_branch() {
        let msg = "KAgent: run run_0a1b2c3d joins t2";
        let r = "refs/heads/kagent/run_0a1b2c3d/joined";
        let zero = "0".repeat(40);
        assert!(refusal("commit-tree", &[A, "-p", A, "-p", B, "-m", msg]).is_none());
        assert!(refusal("update-ref", &["--no-deref", r, A, B]).is_none());
        assert!(refusal("update-ref", &["--no-deref", r, A, &zero]).is_none(), "create only when it does not exist");
        let refused_tree: Vec<Vec<&str>> = vec![
            vec![A, "-p", A, "-m", msg],
            vec![A, "-p", A, "-p", B, "-p", A, "-m", msg],
            vec![A, "-p", A, "-p", B, "-m", "KAgent: run run_0a1b2c3d joins t2; rm -rf /"],
            vec![A, "-p", A, "-p", B, "-m", "anything"],
            vec![A, "-p", A, "-p", B, "-m", "KAgent: run run_zzzzzzzz joins t2"],
            vec![A, "-p", A, "-p", B, "-m", "KAgent: run run_0a1b2c3d joins t123"],
            vec![A, "-p", "HEAD", "-p", B, "-m", msg],
            vec![&A[..12], "-p", A, "-p", B, "-m", msg],
            vec![A, "-p", A, "-p", B, "-F", "file"],
            vec![A, "-p", A, "-p", B, "-m", msg, "-S"],
            vec![A, "-p", A, "-p", B, "--gpg-sign", "-m", msg],
            vec![A, "-p", A, "-p", B],
        ];
        for args in refused_tree {
            assert!(refusal("commit-tree", &args).is_some(), "{args:?}");
        }
        let refused_ref: Vec<Vec<&str>> = vec![
            vec!["--no-deref", "refs/heads/master", A, B],
            vec!["--no-deref", "HEAD", A, B],
            vec!["--no-deref", "refs/heads/kagent/run_0a1b2c3d/t1", A, B],
            vec!["--no-deref", "refs/tags/kagent/run_0a1b2c3d/joined", A, B],
            vec!["--no-deref", "refs/heads/kagent/run_0a1b2c3d/../joined", A, B],
            vec!["--no-deref", "refs/heads/kagent/../master/joined", A, B],
            vec!["--no-deref", r, A],
            vec![r, A, B],
            vec!["-d", r, A],
            vec!["--no-deref", "-d", r, A],
            vec!["--stdin"],
            vec!["--no-deref", "-z", "--stdin"],
            vec!["--no-deref", r, "main", B],
            vec!["--no-deref", r, &A[..12], B],
            vec!["--no-deref", r, &zero, B],
            vec!["--no-deref", r, A, B, "extra"],
            vec!["-m", "x", "--no-deref", r, A, B],
        ];
        for args in refused_ref {
            assert!(refusal("update-ref", &args).is_some(), "{args:?}");
        }
    }

    #[test]
    fn config_reads_one_regexp_only_the_merge_drivers() {
        assert!(refusal("config", &["--get-regexp", DRIVER_PATTERN]).is_none());
        for args in [vec!["--get-regexp", "."], vec!["--get-regexp", DRIVER_PATTERN, "x"], vec!["--get-regexp"], vec!["--get-regexp", "^merge\\..*$"], vec!["--unset", "merge.x.driver"], vec!["--add", "merge.x.driver", "true"]] {
            assert!(refusal("config", &args).is_some(), "{args:?}");
        }
    }

    #[test]
    fn a_refused_merge_tree_starts_nothing() {
        // A program that would leave a mark if it were started: the refusal comes first.
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("git");
        let mark = dir.path().join("ran");
        std::fs::write(&fake, format!("touch '{}'\n", mark.display())).unwrap();
        let git = Git::new(dir.path()).with_program(&fake);
        assert!(git.run("merge-tree", &["--write-tree", "main", "other"]).is_err());
        assert!(!mark.exists());
        assert!(git.run("merge-tree", &["--write-tree", "--name-only", "-z", "--no-messages", A, B]).is_ok_and(|o| o.success));
        assert!(mark.exists(), "the allowed form reaches the program");
    }

    #[test]
    fn a_fake_git_is_read_by_the_shell_and_never_executed_itself() {
        // Executing a script a parallel test's fork may still hold open for writing fails with "Text file busy" (ETXTBSY): the fake
        // is started as `/bin/sh <script>`, so it needs no execute bit and is never executed.
        let dir = tempfile::tempdir().unwrap();
        let (fake, mark) = (dir.path().join("git"), dir.path().join("ran"));
        std::fs::write(&fake, format!("echo \"$*\" > '{}'\n", mark.display())).unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        let out = Git::new(dir.path()).with_program(&fake).run("status", &[]).unwrap();
        assert!(out.success, "{out:?}");
        assert!(std::fs::read_to_string(&mark).unwrap().contains(" status"), "the arguments reach the script");
    }

    #[test]
    fn no_other_place_of_the_workflow_folder_starts_git() {
        // Everything goes through `Git::run` or crate::gitsafe (the reviewer's diff); the workspace-wide list is gitsafe::STARTERS.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/workflow");
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".rs") || matches!(name.as_str(), "worktree_tests.rs" | "conflict_tests.rs" | "gitdir_tests.rs") {
                continue;
            }
            let text = std::fs::read_to_string(entry.path()).unwrap();
            assert!(!text.contains("Command::new(\"git\")"), "{name} starts git by itself");
        }
    }
}
