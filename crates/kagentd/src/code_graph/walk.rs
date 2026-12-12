//! The walk of a project before the code graph starts in it and before each query (mcp-client.md sections 10.4 and 10.5): no link
//! is followed, at most `cap` entries are visited. It finds the first symbolic link whose target leaves the project (coograph reads a
//! linked file), and gives a fingerprint of the tree (the count and the newest modification time outside `.git/` and `.code-graph/`)
//! so the daemon calls `update_graph` only after a change. No file is read.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The folder the server writes into the project.
pub const INDEX_DIR: &str = ".code-graph";

#[derive(Debug, Clone, PartialEq)]
pub struct Scan {
    /// The first link that leaves the project, and where it points.
    pub link_out: Option<(PathBuf, PathBuf)>,
    /// The cap was reached before the walk ended.
    pub capped: bool,
    pub entries: usize,
    pub fingerprint: u64,
}

impl Scan {
    /// Why the project is refused, when it is (the owner's allowance is checked by the caller).
    pub fn refusal(&self, cap: usize) -> Option<String> {
        if let Some((link, target)) = &self.link_out {
            return Some(format!("link outside: {} -> {}", link.display(), target.display()));
        }
        self.capped.then(|| format!("the project has over {cap} entries"))
    }
}

/// A path made absolute against `base` without touching the disk (`..` taken off, `.` dropped).
fn lexical(base: &Path, rel: &Path) -> PathBuf {
    let mut out = if rel.is_absolute() { PathBuf::new() } else { base.to_path_buf() };
    for c in rel.components() {
        match c {
            Component::RootDir => out.push("/"),
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir | Component::Prefix(_) => {}
            Component::Normal(n) => out.push(n),
        }
    }
    out
}

/// Where a link points: canonicalized when it resolves, else resolved against its folder without the disk (a dangling link).
fn target_of(link: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(link) {
        return real;
    }
    let rel = std::fs::read_link(link).unwrap_or_default();
    lexical(link.parent().unwrap_or(Path::new("/")), &rel)
}

/// Walk `root` (canonical). Stops at `cap` entries, and at the first link that leaves it unless `past_links` (a project the owner
/// allowed: the link is still named, the walk goes on for the fingerprint).
pub fn scan(root: &Path, cap: usize, past_links: bool) -> Scan {
    let mut first_out: Option<(PathBuf, PathBuf)> = None;
    let mut stack: Vec<(PathBuf, bool)> = vec![(root.to_path_buf(), true)];
    let (mut entries, mut newest, mut counted) = (0usize, 0u128, 0usize);
    while let Some((dir, fingerprinted)) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            entries += 1;
            if entries > cap {
                return Scan { link_out: first_out, capped: true, entries, fingerprint: 0 };
            }
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            let name = entry.file_name();
            let inside = fingerprinted && !(dir == root && (name == ".git" || name == INDEX_DIR));
            if inside {
                counted += 1;
                let t = meta.modified().ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                newest = newest.max(t);
            }
            if meta.file_type().is_symlink() {
                let target = target_of(&path);
                if !target.starts_with(root) {
                    if !past_links {
                        return Scan { link_out: Some((path, target)), capped: false, entries, fingerprint: 0 };
                    }
                    first_out.get_or_insert((path, target));
                }
            } else if meta.is_dir() {
                stack.push((path, inside));
            }
        }
    }
    // A file added or removed changes the count (and its folder's time, below the top); an edit changes the newest time.
    let mut h = DefaultHasher::new();
    (counted, newest).hash(&mut h);
    Scan { link_out: first_out, capped: false, entries, fingerprint: h.finish() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap().join("p");
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        std::fs::write(root.join("src/a.rs"), "fn a() {}").unwrap();
        std::fs::write(root.join("src/deep/b.rs"), "fn b() {}").unwrap();
        (dir, root)
    }

    #[test]
    fn a_link_inside_is_fine_and_a_link_out_is_named() {
        let (dir, root) = project();
        symlink(root.join("src/a.rs"), root.join("src/alias.rs")).unwrap();
        symlink("../a.rs", root.join("src/deep/up.rs")).unwrap();
        assert_eq!(scan(&root, 1000, false).refusal(1000), None);
        let secret = dir.path().join("secret.txt");
        std::fs::write(&secret, "s").unwrap();
        symlink(&secret, root.join("src/deep/leak.rs")).unwrap();
        let s = scan(&root, 1000, false);
        assert_eq!(s.link_out, Some((root.join("src/deep/leak.rs"), std::fs::canonicalize(&secret).unwrap())));
        assert!(s.refusal(1000).unwrap().starts_with("link outside: "));
        let allowed = scan(&root, 1000, true);
        assert!(allowed.link_out.is_some() && allowed.fingerprint != 0, "an allowed project is walked to its end for the fingerprint");
    }

    #[test]
    fn a_dangling_link_out_and_a_link_in_the_index_folder_are_found_too() {
        let (_dir, root) = project();
        symlink("../../../etc/nothing-here", root.join("src/dangling")).unwrap();
        assert!(scan(&root, 1000, false).link_out.is_some(), "resolved without the disk, it still leaves");
        std::fs::remove_file(root.join("src/dangling")).unwrap();
        std::fs::create_dir_all(root.join(INDEX_DIR)).unwrap();
        symlink("/home/someone/.bashrc", root.join(INDEX_DIR).join("graph.db")).unwrap();
        assert!(scan(&root, 1000, false).link_out.is_some(), "a planted graph.db would make the server write outside");
    }

    #[test]
    fn the_cap_stops_the_walk() {
        let (_dir, root) = project();
        for i in 0..20 {
            std::fs::write(root.join(format!("f{i}")), "").unwrap();
        }
        let s = scan(&root, 10, false);
        assert!(s.capped && s.refusal(10).unwrap().contains("over 10 entries"));
        assert!(!scan(&root, 1000, false).capped);
    }

    #[test]
    fn the_fingerprint_moves_with_a_change_and_not_with_the_index_or_git() {
        let (_dir, root) = project();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let first = scan(&root, 1000, false).fingerprint;
        assert_eq!(scan(&root, 1000, false).fingerprint, first, "nothing changed");
        std::fs::create_dir_all(root.join(INDEX_DIR)).unwrap();
        std::fs::write(root.join(INDEX_DIR).join("graph.db"), "db").unwrap();
        std::fs::write(root.join(".git/index"), "i").unwrap();
        assert_eq!(scan(&root, 1000, false).fingerprint, first, "the index and git's own files are not a change of the project");
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(root.join("src/deep/b.rs"), "fn b() { changed() }").unwrap();
        let edited = scan(&root, 1000, false).fingerprint;
        assert_ne!(edited, first, "an edited file");
        std::fs::write(root.join("new.rs"), "").unwrap();
        assert_ne!(scan(&root, 1000, false).fingerprint, edited, "an added file");
    }
}
