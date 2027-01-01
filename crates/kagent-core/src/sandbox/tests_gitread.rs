//! The sandbox of git reading a repository (security-checks.md section 16.1): the line, and nothing without `bwrap`.

use std::path::Path;

use super::{command, command_line, prlimit, Boxed, Refused};
use crate::sandbox::{Mechanism, Probe};

#[test]
fn without_bwrap_nothing_is_started() {
    let dir = tempfile::tempdir().unwrap();
    for mechanism in [None, Some(Mechanism::Unshare)] {
        let probe = Probe { mechanism, scope: false, tried: Vec::new(), missing: None };
        let boxed = Boxed { probe, prlimit: prlimit(), sha256: false };
        assert_eq!(command(&boxed, dir.path(), "ls-files", &["-z"]).err(), Some(Refused::NoSandbox));
    }
}

#[test]
fn the_line_cuts_the_network_binds_the_repository_read_only_and_hides_its_info_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git/info")).unwrap();
    let line = command_line(dir.path(), Path::new("/usr/bin/prlimit"), true, false, false, &["git".into(), "log".into()]).unwrap();
    let repo = dir.path().display().to_string();
    let has = |w: &[&str]| line.windows(w.len()).any(|x| x.iter().zip(w).all(|(a, b)| a == b));
    assert!(line[0] == "bwrap" && line.iter().any(|a| a == "--unshare-net") && line.iter().any(|a| a == "--clearenv"));
    assert!(has(&["--ro-bind", &repo, &repo]) && has(&["--tmpfs", &format!("{repo}/.git/info")]) && has(&["--remount-ro", "/"]));
    assert!(!line.iter().any(|a| a == "--bind"), "nothing is writable");
    assert!(has(&["--setenv", "GIT_CONFIG_GLOBAL", "/dev/null"]) && line.ends_with(&["git".into(), "log".into()]));
}

#[test]
fn git_memory_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    for scope in [true, false] {
        let probe = Probe { mechanism: Some(Mechanism::Bwrap), scope, tried: Vec::new(), missing: None };
        let boxed = Boxed { probe, prlimit: Some("/usr/bin/prlimit".into()), sha256: false };
        let command = command(&boxed, dir.path(), "log", &["--all"]).unwrap();
        let command = command.as_std();
        let mut line = vec![command.get_program().to_string_lossy().into_owned()];
        line.extend(command.get_args().map(|a| a.to_string_lossy().into_owned()));
        let has = |a: &str| line.iter().any(|x| x == a);
        assert_eq!(line[0] == "systemd-run" && has("--scope") && has("--property=MemoryMax=2048M") && has("--property=TasksMax=64"), scope, "{line:?}");
        assert_eq!(has("--as=4294967296"), !scope, "{line:?}");
        assert!(has("core.packedGitLimit=1g") && has("core.commitGraph=false"), "{line:?}");
    }
}

/// Git before 2.41 ignores `GIT_ATTR_SOURCE`: the log runs where there is no `.gitattributes` to find.
#[test]
fn the_log_has_an_empty_work_tree_and_no_index_and_the_lists_keep_theirs() {
    let dir = tempfile::tempdir().unwrap();
    let boxed = Boxed { probe: Probe { mechanism: Some(Mechanism::Bwrap), scope: false, tried: Vec::new(), missing: None }, prlimit: Some("/usr/bin/prlimit".into()), sha256: false };
    let gitdir = dir.path().join(".git").display().to_string();
    for (sub, apart) in [("log", true), ("ls-files", false), ("ls-tree", false), ("rev-parse", false)] {
        let command = command(&boxed, dir.path(), sub, &[]).unwrap();
        let line: Vec<String> = command.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let has = |w: &[&str]| line.windows(w.len()).any(|x| x.iter().zip(w).all(|(a, b)| a == b));
        for part in [&["--dir", "/kagent-empty"][..], &["--setenv", "GIT_WORK_TREE", "/kagent-empty"], &["--setenv", "GIT_INDEX_FILE", "/kagent-empty/index"], &["--setenv", "GIT_DIR", &gitdir], &["-C", "/kagent-empty"]] {
            assert_eq!(has(part), apart, "{sub}: {part:?}");
        }
        assert!(has(&["-c", "diff.default.binary=auto"]), "{sub}");
    }
}

#[test]
fn an_info_that_is_no_folder_is_refused() {
    let boxed = Boxed { probe: Probe { mechanism: Some(Mechanism::Bwrap), scope: false, tried: Vec::new(), missing: None }, prlimit: Some("/usr/bin/prlimit".into()), sha256: false };
    for kind in ["link", "dangling", "file"] {
        let dir = tempfile::tempdir().unwrap();
        let (git, info) = (dir.path().join(".git"), dir.path().join(".git/info"));
        std::fs::create_dir_all(git.join("other")).unwrap();
        match kind {
            "link" => std::os::unix::fs::symlink("other", &info).unwrap(),
            "dangling" => std::os::unix::fs::symlink("nowhere", &info).unwrap(),
            _ => std::fs::write(&info, "x").unwrap(),
        }
        assert_eq!(command(&boxed, dir.path(), "log", &[]).err(), Some(Refused::Repository), "{kind}");
    }
}
