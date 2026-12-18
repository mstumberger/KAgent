//! The diff the reviewer is shown (workflows.md section 3.3): `git diff HEAD` of the task's files, read-only, no pager, no
//! configured helper programs.

use std::path::Path;
use std::process::Command;

const MAX_DIFF_BYTES: usize = 40_000;

/// The one hardened way into the tree (crate::gitsafe): its git folder checked, no hook, filter, external diff, text conversion or
/// submodule.
fn git(project: &str, sub: &str, args: &[&str]) -> Result<Command, String> {
    crate::gitsafe::command(Path::new(project), sub, args)
}

/// Paths relative to the project: an absolute one inside it is made relative, one outside is dropped.
pub fn relative(project: &str, files: &[String]) -> Vec<String> {
    files
        .iter()
        .filter_map(|f| {
            let p = Path::new(f);
            if p.is_absolute() {
                p.strip_prefix(project).ok().map(|r| r.to_string_lossy().to_string())
            } else {
                Some(f.clone())
            }
        })
        .filter(|f| !f.is_empty() && !f.starts_with('-'))
        .collect()
}

/// The diff of `files` (all changes when empty) against the last commit, with the untracked files named; text for a reviewer.
pub fn diff(project: &str, files: &[String]) -> String {
    let inside = git(project, "rev-parse", &["--is-inside-work-tree"]).map(|mut c| c.output());
    match inside {
        Err(why) => return format!("no git diff: {why}; read the files"),
        Ok(o) if !o.as_ref().is_ok_and(|o| o.status.success()) => return "no git diff: the project is not a git repository; read the files".into(),
        Ok(_) => {}
    }
    // A diff of the working tree runs the clean filters of the repository: the guard first (coders.md section 8.2).
    if let Err(why) = super::worktree::guard_dir(Path::new(project)) {
        return format!("no git diff: not read: {why}; read the files");
    }
    let rel = relative(project, files);
    let mut args = vec!["--no-color", "-M", "HEAD", "--"];
    args.extend(rel.iter().map(String::as_str));
    let mut out = match git(project, "diff", &args).map(|mut c| c.output()) {
        Ok(Ok(o)) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        Ok(Ok(o)) => format!("git diff failed: {}", String::from_utf8_lossy(&o.stderr).trim()),
        Ok(Err(e)) => format!("git could not run: {e}"),
        Err(why) => format!("no git diff: {why}"),
    };
    let mut args = vec!["--others", "--exclude-standard", "--"];
    args.extend(rel.iter().map(String::as_str));
    if let Ok(Ok(o)) = git(project, "ls-files", &args).map(|mut c| c.output()) {
        let names = String::from_utf8_lossy(&o.stdout).lines().take(30).collect::<Vec<_>>().join(", ");
        if !names.is_empty() {
            out.push_str(&format!("\nNew files not yet tracked by git (read them): {names}\n"));
        }
    }
    if out.len() > MAX_DIFF_BYTES {
        out = format!("{}\n(cut: the diff is longer than {MAX_DIFF_BYTES} bytes; read the files)", crate::util::truncate_str(&out, MAX_DIFF_BYTES));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_become_relative_and_outside_ones_go() {
        let out = relative("/p", &["/p/src/a.rs".into(), "/other/b.rs".into(), "c.rs".into(), "-rf".into()]);
        assert_eq!(out, ["src/a.rs", "c.rs"]);
    }

    #[test]
    fn a_folder_that_is_no_repository_says_so() {
        let dir = tempfile::tempdir().unwrap();
        assert!(diff(dir.path().to_str().unwrap(), &[]).starts_with("no git diff"));
    }
}
