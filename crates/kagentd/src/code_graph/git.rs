//! The two places the code graph meets git (mcp-client.md sections 10.4 and 10.5): the server indexes the whole repository its folder
//! is in, so a folder inside a bigger repository is refused; and `.code-graph/` is added to the project's local exclude file, only when
//! that file is plainly the project's own. No git program is run and `.gitignore` is never touched.

use std::io::Write;
use std::path::{Path, PathBuf};

/// The line added to `.git/info/exclude`.
pub const LINE: &str = ".code-graph/";

/// A git repository above `folder` (canonical) that `folder` is not the top of: the server would index and write into all of it.
pub fn repository_above(folder: &Path) -> Option<PathBuf> {
    if std::fs::symlink_metadata(folder.join(".git")).is_ok() {
        return None;
    }
    folder.ancestors().skip(1).find(|a| std::fs::symlink_metadata(a.join(".git")).is_ok()).map(Path::to_path_buf)
}

/// What happened to the exclude file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exclude {
    Added,
    AlreadyThere,
    /// Not a git repository: nothing to do.
    NoRepository,
    /// The owner adds the line by hand: the reason (a `.git` file, a link).
    ByHand(String),
}

/// Add `.code-graph/` to `<folder>/.git/info/exclude` once: only when `.git` is a real folder of the project, and `info` and `exclude`
/// are not links (a project's own content must not choose where KAgent writes).
pub fn add_exclude(folder: &Path) -> Exclude {
    let git = folder.join(".git");
    let Ok(meta) = std::fs::symlink_metadata(&git) else { return Exclude::NoRepository };
    if meta.file_type().is_symlink() {
        return Exclude::ByHand(".git is a link".into());
    }
    if !meta.is_dir() {
        return Exclude::ByHand(".git is a file (a worktree or a submodule): its exclude file is elsewhere".into());
    }
    let info = git.join("info");
    match std::fs::symlink_metadata(&info) {
        Ok(m) if m.file_type().is_symlink() || !m.is_dir() => return Exclude::ByHand(".git/info is not a plain folder".into()),
        Ok(_) => {}
        Err(_) => {
            if let Err(e) = std::fs::create_dir(&info) {
                return Exclude::ByHand(format!(".git/info could not be made: {e}"));
            }
        }
    }
    let file = info.join("exclude");
    let text = match std::fs::symlink_metadata(&file) {
        Ok(m) if m.file_type().is_symlink() || !m.is_file() => return Exclude::ByHand(".git/info/exclude is not a plain file".into()),
        Ok(_) => std::fs::read_to_string(&file).unwrap_or_default(),
        Err(_) => String::new(),
    };
    if text.lines().any(|l| matches!(l.trim(), LINE | ".code-graph" | "/.code-graph/" | "/.code-graph")) {
        return Exclude::AlreadyThere;
    }
    let mut add = String::new();
    if !text.is_empty() && !text.ends_with('\n') {
        add.push('\n');
    }
    add.push_str(LINE);
    add.push('\n');
    let written = std::fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut f| f.write_all(add.as_bytes()));
    match written {
        Ok(()) => Exclude::Added,
        Err(e) => Exclude::ByHand(format!(".git/info/exclude could not be written: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap().join("p");
        std::fs::create_dir_all(root.join(".git/info")).unwrap();
        std::fs::write(root.join(".git/info/exclude"), "# git ls-files --others --exclude-from=.git/info/exclude\n*.swp").unwrap();
        (dir, root)
    }

    #[test]
    fn the_line_is_added_once_and_gitignore_is_left_alone() {
        let (_dir, root) = repo();
        std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
        assert_eq!(add_exclude(&root), Exclude::Added);
        assert_eq!(add_exclude(&root), Exclude::AlreadyThere);
        assert_eq!(std::fs::read_to_string(root.join(".git/info/exclude")).unwrap(), "# git ls-files --others --exclude-from=.git/info/exclude\n*.swp\n.code-graph/\n");
        assert_eq!(std::fs::read_to_string(root.join(".gitignore")).unwrap(), "target/\n");
    }

    #[test]
    fn no_repository_a_git_file_and_links_are_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(add_exclude(&plain), Exclude::NoRepository);
        let worktree = dir.path().join("wt");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(worktree.join(".git"), "gitdir: /somewhere/else\n").unwrap();
        assert!(matches!(add_exclude(&worktree), Exclude::ByHand(why) if why.contains("a file")));
        let (_d, root) = repo();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, "").unwrap();
        std::fs::remove_file(root.join(".git/info/exclude")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join(".git/info/exclude")).unwrap();
        assert!(matches!(add_exclude(&root), Exclude::ByHand(_)));
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "", "nothing written through the link");
    }

    #[test]
    fn a_folder_inside_a_bigger_repository_is_found() {
        let (_dir, root) = repo();
        std::fs::create_dir_all(root.join("crates/a")).unwrap();
        assert_eq!(repository_above(&root.join("crates/a")), Some(root.clone()));
        assert_eq!(repository_above(&root), None, "the top itself");
    }
}
