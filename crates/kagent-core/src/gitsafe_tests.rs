use std::path::{Path, PathBuf};

use super::*;

/// The ways a source file starts git itself.
const PATTERNS: [&str; 9] = ["Command::new(\"git\")", "\"git\".to_string()", "\"git\".into()", "\"git\".to_owned()", "[\"git\"", "vec![\"git\"", "run(\"git\"", "PathBuf::from(\"git\")", "OsString::from(\"git\")"];

pub(super) fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    rel.contains("/tests/") || name.starts_with("tests") || name.ends_with("tests.rs") || name.ends_with("_test.rs")
}

pub(super) fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && !p.ends_with("target") && !p.ends_with("node_modules") {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn every_file_that_starts_git_is_on_the_list() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = std::fs::canonicalize(root).unwrap();
    let mut files = Vec::new();
    walk(&root.join("crates"), &mut files);
    walk(&root.join("app/src"), &mut files);
    assert!(files.len() > 200, "the sources were found");
    let mut found: Vec<String> = files
        .iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(&root).ok()?.to_string_lossy().to_string();
            if is_test_file(&rel) {
                return None;
            }
            let text = std::fs::read_to_string(p).ok()?;
            PATTERNS.iter().any(|pat| text.contains(pat)).then_some(rel)
        })
        .collect();
    found.sort();
    let mut listed: Vec<String> = STARTERS.iter().map(|(f, _)| f.to_string()).collect();
    listed.sort();
    assert_eq!(found, listed, "a file that starts git goes through kagent_core::gitsafe, or is put on gitsafe::STARTERS with its verdict (workflows.md section 29.9)");
}

#[test]
fn every_call_is_checked_and_hardened() {
    let dir = tempfile::tempdir().unwrap();
    let v = argv(dir.path(), &[], "diff", &["HEAD"]).unwrap();
    let at = |s: &str| v.iter().position(|a| a == s).unwrap();
    for c in ["core.hooksPath=/dev/null", "core.fsmonitor=false", "submodule.recurse=false", "diff.ignoreSubmodules=all", "diff.external="] {
        assert!(at(c) < at("diff"), "{c}");
    }
    assert!(at("--ignore-submodules=all") > at("diff") && at("--no-textconv") < at("HEAD"));
    assert_eq!(sub_flags("status"), ["--ignore-submodules=all"]);
    std::fs::write(dir.path().join(".git"), "gitdir: /nowhere\n").unwrap();
    assert!(argv(dir.path(), &[], "status", &[]).unwrap_err().contains("not the one KAgent made"));
    assert!(command(dir.path(), "status", &[]).is_err());
}

#[test]
fn every_call_carries_no_background_maintenance() {
    // An end commit must never start a detached `git gc` in the owner's repository (coders.md section 8.2).
    let dir = tempfile::tempdir().unwrap();
    for sub in ["rev-parse", "status", "worktree", "add", "commit", "diff", "log", "rev-list", "merge-base", "config", "check-ignore", "merge-tree", "commit-tree", "update-ref"] {
        let v = argv(dir.path(), &[], sub, &[]).unwrap();
        let at = v.iter().position(|a| a == sub).unwrap();
        let before = &v[..at];
        assert!(before.windows(2).any(|w| w == ["-c", "gc.auto=0"]) && before.windows(2).any(|w| w == ["-c", "maintenance.auto=false"]), "{sub}: {v:?}");
    }
}

#[test]
fn every_call_starts_no_transport_and_no_signature_program() {
    // coders.md section 8.2: no lazy fetch of a partial clone, no gpg or ssh to check a signature on `log` or `show`.
    let dir = tempfile::tempdir().unwrap();
    for sub in ["rev-parse", "status", "worktree", "add", "commit", "diff", "log", "show", "rev-list", "merge-base", "config", "check-ignore", "merge-tree", "commit-tree", "update-ref"] {
        let v = argv(dir.path(), &[], sub, &[]).unwrap();
        let before = &v[..v.iter().position(|a| a == sub).unwrap()];
        assert!(before.windows(2).any(|w| w == ["-c", "protocol.allow=never"]) && before.windows(2).any(|w| w == ["-c", "log.showSignature=false"]), "{sub}: {v:?}");
        let cmd = command(dir.path(), sub, &[]).unwrap();
        assert!(cmd.get_envs().any(|(k, v)| k == "GIT_NO_LAZY_FETCH" && v == Some(std::ffi::OsStr::new("1"))), "{sub}");
    }
    for sub in ["log", "show"] {
        assert!(argv(dir.path(), &[], sub, &[]).unwrap().contains(&"--no-show-signature".to_string()), "{sub}");
    }
}
