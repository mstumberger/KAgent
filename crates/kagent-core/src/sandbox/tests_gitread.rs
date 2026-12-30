//! The sandbox of git reading a repository (security-checks.md section 16.1): the line, and nothing without `bwrap`.

use std::path::Path;

use super::{command, command_line, Refused};
use crate::sandbox::{Mechanism, Probe};

#[test]
fn without_bwrap_nothing_is_started() {
    let dir = tempfile::tempdir().unwrap();
    for mechanism in [None, Some(Mechanism::Unshare)] {
        let probe = Probe { mechanism, scope: false, tried: Vec::new(), missing: None };
        assert_eq!(command(&probe, dir.path(), "ls-files", &["-z"]).err(), Some(Refused::NoSandbox));
    }
}

#[test]
fn the_line_cuts_the_network_binds_the_repository_read_only_and_hides_its_info_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git/info")).unwrap();
    let line = command_line(dir.path(), Path::new("/usr/bin/prlimit"), &["git".into(), "log".into()]);
    let repo = dir.path().display().to_string();
    let has = |w: &[&str]| line.windows(w.len()).any(|x| x.iter().zip(w).all(|(a, b)| a == b));
    assert!(line[0] == "bwrap" && line.iter().any(|a| a == "--unshare-net") && line.iter().any(|a| a == "--clearenv"));
    assert!(has(&["--ro-bind", &repo, &repo]) && has(&["--tmpfs", &format!("{repo}/.git/info")]) && has(&["--remount-ro", "/"]));
    assert!(!line.iter().any(|a| a == "--bind"), "nothing is writable");
    assert!(has(&["--setenv", "GIT_CONFIG_GLOBAL", "/dev/null"]) && line.ends_with(&["git".into(), "log".into()]));
}
