use super::*;

#[test]
fn only_the_listed_commands_run_and_what_could_lose_work_is_refused_before_it_starts() {
    for sub in ["push", "merge", "rebase", "reset", "clean", "checkout", "switch", "branch", "fetch", "pull", "stash", "tag", "restore", "gc", "prune", "cherry-pick", "revert", "am", "apply"] {
        assert!(refusal(sub, &[]).is_some_and(|w| w.contains("not one of the commands")), "{sub}");
    }
    // `remote` and `cat-file` only in the push step's read forms (workflows.md section 30.7).
    for args in [vec![], vec!["update"], vec!["add", "x", "/tmp/x"], vec!["set-url", "origin", "x"], vec!["get-url", "origin"], vec!["get-url", "--push", "--receive-pack=x"], vec!["get-url", "--push", "https://x/y"], vec!["prune", "origin"]] {
        assert!(refusal("remote", &args).is_some(), "{args:?}");
    }
    assert!(refusal("remote", &["get-url", "--push", "origin"]).is_none());
    assert!(refusal("cat-file", &["-t", A]).is_none() && refusal("cat-file", &["-p", A]).is_some() && refusal("cat-file", &["-t", "HEAD"]).is_some() && refusal("cat-file", &["--batch"]).is_some());
    assert!(refusal("config", &["--list", "--show-scope", "--show-origin", "-z"]).is_none() && refusal("config", &["--list"]).is_some());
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
