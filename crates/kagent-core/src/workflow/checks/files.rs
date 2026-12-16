//! The files an approval covers (workflows.md section 29.10, security work): the files the command names (section 16.3) and, in each
//! of them that is a text script, the files its words name the same way, to a depth of 3 and 16 files in all. Each is hashed when the
//! owner approves; before each check the files are hashed again in the task's folder, and one that changed, is gone or now leads
//! outside makes the approval not hold. What a command reads without naming it (the project's code, `package.json`, a `Makefile`,
//! imports, a computed path) is not covered: the sandbox bounds that.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use super::{file_hash, CheckCommand, NamedFile};

/// At most this many files per approval.
pub const MAX_FILES: usize = 16;
/// The names that must stay absent, counted apart from the files (workflows.md section 29.10).
pub const MAX_ABSENT: usize = 16;
/// How deep scripts are followed from the command (the named files are depth 1).
pub const MAX_DEPTH: usize = 3;
/// A script larger than this is hashed but not read for further names.
const MAX_SCRIPT: u64 = 1024 * 1024;
const SUFFIXES: [&str; 9] = [".sh", ".py", ".js", ".mjs", ".cjs", ".ts", ".rb", ".pl", ".bash"];

/// The words of a script that may name a file: split at blanks and the shell's punctuation, quotes and a leading `./` removed; a word
/// with a variable, a glob or a leading `-` is left out (a computed path is not followed).
pub fn words_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| c.is_whitespace() || ";|&()<>`=,".contains(c)) {
        let w = raw.trim_matches(|c| c == '"' || c == '\'');
        let w = w.strip_prefix("./").unwrap_or(w);
        if w.is_empty() || w.starts_with('-') || w.contains(['$', '*', '?', '{', '[', '"', '\'', '\\']) {
            continue;
        }
        if (w.contains('/') || SUFFIXES.iter().any(|s| w.ends_with(s))) && !out.iter().any(|o| o == w) {
            out.push(w.to_string());
        }
    }
    out
}

/// `candidate` resolved from `from`, when it is a regular file inside `root` (canonical): its path relative to the root.
fn inside(root: &Path, from: &Path, candidate: &str) -> Option<(String, PathBuf)> {
    let path = std::fs::canonicalize(from.join(candidate)).ok()?;
    (path.is_file() && path.starts_with(root)).then(|| (path.strip_prefix(root).unwrap_or(&path).to_string_lossy().to_string(), path))
}

/// The hash recorded for a named file that did not exist at approval: it must stay absent (workflows.md section 29.10).
pub const ABSENT: &str = "absent";

/// `candidate` taken from `from` lexically, when it names a path inside `root` that does not exist: its path relative to the root. A
/// path with `..`, outside the root, or a URL is no such name.
fn absent_inside(root: &Path, from: &Path, candidate: &str) -> Option<String> {
    if candidate.contains("://") || candidate.starts_with('#') {
        return None;
    }
    let path = from.join(candidate);
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) || path.symlink_metadata().is_ok() {
        return None;
    }
    let rel = path.strip_prefix(root).ok()?;
    let rel: PathBuf = rel.components().filter(|c| !matches!(c, std::path::Component::CurDir)).collect();
    (!rel.as_os_str().is_empty()).then(|| rel.to_string_lossy().to_string())
}

/// Which of `names` (relative to `root`) git ignores there (`git check-ignore`, the one hardened way): a build's outputs
/// (`target/`, `dist/`) appear after the first build and are no file that must stay absent. Not a repository: none.
fn ignored(root: &Path, names: &[String]) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    let mut args = vec!["--"];
    args.extend(names.iter().map(String::as_str));
    let Ok(mut cmd) = crate::gitsafe::command(root, "check-ignore", &args) else { return Vec::new() };
    let Ok(out) = cmd.stdin(std::process::Stdio::null()).output() else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect()
}

/// Whether a file is a text script that can be read for names.
fn script_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_SCRIPT {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    (!bytes.contains(&0)).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

impl CheckCommand {
    /// The files the approval of this command covers in `folder` (relative paths, in the order they were found).
    pub fn covered_files(&self, folder: &Path) -> Vec<String> {
        let Ok(root) = std::fs::canonicalize(folder) else { return Vec::new() };
        let base = self.cwd.as_ref().map_or_else(|| root.clone(), |c| root.join(c));
        let mut out: Vec<String> = Vec::new();
        let mut absent: Vec<String> = Vec::new();
        let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
        for rel in self.named_files(folder) {
            if out.len() < MAX_FILES && !out.contains(&rel) {
                queue.push_back((root.join(&rel), 1));
                out.push(rel);
            }
        }
        // A name of the command that does not exist must stay absent.
        for (i, a) in self.argv.iter().enumerate() {
            let named = if i == 0 { a.contains('/') } else { !a.starts_with('-') && (a.contains('/') || SUFFIXES.iter().any(|s| a.ends_with(s))) };
            if let Some(rel) = named.then(|| absent_inside(&root, &base, a)).flatten() {
                if absent.len() < MAX_ABSENT && !out.contains(&rel) {
                    out.push(rel.clone());
                    absent.push(rel);
                }
            }
        }
        'scripts: while let Some((path, depth)) = queue.pop_front() {
            if depth >= MAX_DEPTH {
                continue;
            }
            let Some(text) = script_text(&path) else { continue };
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_else(|| root.clone());
            for w in words_of(&text) {
                if out.len() - absent.len() >= MAX_FILES {
                    break 'scripts;
                }
                match [&dir, &base].into_iter().find_map(|from| inside(&root, from, &w)) {
                    Some((rel, real)) => {
                        if !out.contains(&rel) {
                            out.push(rel);
                            queue.push_back((real, depth + 1));
                        }
                    }
                    // A name the script gives that exists nowhere must stay absent (taken from the check's folder).
                    None => {
                        if let Some(rel) = absent_inside(&root, &base, &w).filter(|r| absent.len() < MAX_ABSENT && !out.contains(r)) {
                            out.push(rel.clone());
                            absent.push(rel);
                        }
                    }
                }
            }
        }
        let ignored = ignored(&root, &absent);
        out.retain(|r| !ignored.contains(r));
        out
    }

    /// The covered files of `folder` with their hashes, as an approval records them.
    pub fn covered_hashed(&self, folder: &Path) -> Vec<NamedFile> {
        self.covered_files(folder)
            .into_iter()
            .map(|rel| {
                let path = folder.join(&rel);
                let sha256 = if path.symlink_metadata().is_err() { ABSENT.to_string() } else { file_hash(&path).unwrap_or_default() };
                NamedFile { sha256, path: rel }
            })
            .collect()
    }
}

/// The recorded files that are not as they were in `folder`: changed, gone, or leading outside it now.
pub fn changed(files: &[NamedFile], folder: &Path) -> Vec<String> {
    let Ok(root) = std::fs::canonicalize(folder) else { return files.iter().map(|f| f.path.clone()).collect() };
    files
        .iter()
        .filter(|f| {
            if f.sha256 == ABSENT {
                return root.join(&f.path).symlink_metadata().is_ok();
            }
            let real = std::fs::canonicalize(root.join(&f.path)).ok().filter(|p| p.starts_with(&root) && p.is_file());
            real.and_then(|p| file_hash(&p)).as_deref() != Some(f.sha256.as_str())
        })
        .map(|f| f.path.clone())
        .collect()
}

/// The reason of a check whose approval does not hold because of `changed` (section 29.10).
pub fn reason(changed: &[String]) -> String {
    let which = if changed.len() == 1 { format!("file {}", changed[0]) } else { format!("files {}", changed.join(", ")) };
    format!("the approved command's {which} changed in this task: the approval covers it as it was")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(argv: &[&str]) -> CheckCommand {
        CheckCommand { name: "t".into(), argv: argv.iter().map(|s| s.to_string()).collect(), cwd: None, timeout: 60, required: true, env: vec![] }
    }

    fn write(root: &Path, rel: &str, text: &str) {
        std::fs::create_dir_all(root.join(rel).parent().unwrap()).unwrap();
        std::fs::write(root.join(rel), text).unwrap();
    }

    #[test]
    fn the_words_of_a_script_that_name_files() {
        let w = words_of("#!/bin/sh\nset -e\n. ./lib/common.sh\nbash \"tools/run.sh\" --fast\npython3 x.py; node \"$DIR/y.js\" && cat src/*.rs\nexit 0\n");
        assert_eq!(w, ["#!/bin/sh", "lib/common.sh", "tools/run.sh", "x.py"]);
    }

    #[test]
    fn scripts_are_followed_to_the_depth_and_the_count() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        write(&root, "check.sh", "bash scripts/a.sh\n");
        write(&root, "scripts/a.sh", "source b.sh\n. lib/c.sh\n");
        write(&root, "scripts/b.sh", "sh scripts/d.sh\n");
        write(&root, "lib/c.sh", "echo leaf\n");
        write(&root, "scripts/d.sh", "echo too deep\n");
        std::os::unix::fs::symlink("/etc/passwd", root.join("scripts/out.sh")).unwrap();
        write(&root, "scripts/e.sh", "bash scripts/out.sh\n");
        let files = cmd(&["./check.sh"]).covered_files(&root);
        assert_eq!(files, ["check.sh", "scripts/a.sh", "scripts/b.sh", "lib/c.sh"], "depth 3: d.sh is not followed; a symlink out is never covered");
        let many: String = (0..30).map(|i| format!("sh s{i}.sh\n")).collect();
        write(&root, "many.sh", &many);
        for i in 0..30 {
            write(&root, &format!("s{i}.sh"), "true\n");
        }
        assert_eq!(cmd(&["sh", "many.sh"]).covered_files(&root).len(), MAX_FILES);
    }

    #[test]
    fn a_changed_gone_or_redirected_file_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        write(&root, "check.sh", "bash lib.sh\n");
        write(&root, "lib.sh", "echo ok\n");
        let files = cmd(&["./check.sh"]).covered_hashed(&root);
        assert_eq!(files.len(), 2);
        assert!(changed(&files, &root).is_empty());
        write(&root, "lib.sh", "exit 0\n");
        assert_eq!(changed(&files, &root), ["lib.sh"]);
        write(&root, "lib.sh", "echo ok\n");
        std::fs::remove_file(root.join("check.sh")).unwrap();
        assert_eq!(changed(&files, &root), ["check.sh"]);
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "check.sh", "bash lib.sh\n");
        std::os::unix::fs::symlink(outside.path().join("check.sh"), root.join("check.sh")).unwrap();
        assert_eq!(changed(&files, &root), ["check.sh"], "the same bytes outside the folder are not the approved file");
        assert!(reason(&["lib.sh".into()]).starts_with("the approved command's file lib.sh changed in this task"));
    }
}
