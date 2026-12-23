//! What is never touched (docs/specs/health.md section 6). Every rule is a pure function here, used
//! by the plan, checked again at execution, and tested.

use std::path::{Component, Path, PathBuf};

/// Names a RAM-backed leftover may have: (prefix, the id it is grouped under).
pub const LEFTOVER_PATTERNS: &[(&str, &str)] = &[
    ("kagent-", "kagent"),
    ("puppeteer_dev_", "puppeteer"),
    ("playwright_", "playwright"),
    ("playwright-", "playwright"),
    (".org.chromium.", "chromium"),
    (".com.google.Chrome.", "chrome"),
    ("rust_mozprofile", "geckodriver"),
    ("scoped_dir", "chromium-scoped"),
];

/// The pattern a folder name matches, if any.
pub fn leftover_pattern(name: &str) -> Option<&'static str> {
    LEFTOVER_PATTERNS.iter().find(|(p, _)| name.starts_with(p) && name.len() > p.len()).map(|(_, id)| *id)
}

/// The group a RAM-backed entry is listed under: its pattern, else its leading letters.
pub fn name_prefix(name: &str) -> String {
    if let Some(p) = leftover_pattern(name) {
        return p.to_string();
    }
    let letters: String = name.trim_start_matches('.').chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if letters.is_empty() { "other".into() } else { letters }
}

/// The caches under the home that may be removed (moved to the trash): everything else under the
/// home is refused. Relative to the home.
pub const KNOWN_CACHES: &[&str] = &[".cache/thumbnails", ".cache/pip", ".cache/yarn", ".cache/go-build", ".cache/mesa_shader_cache", ".cache/fontconfig", ".npm/_cacache"];

/// A path under the home that is on the allow-list: one of `KNOWN_CACHES`, or `~/.cache/kagent-*`. No
/// `..`, no relative path, and not a parent of a listed cache (`~/.cache` itself is refused).
pub fn is_known_cache(home: &Path, path: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return false;
    }
    let Ok(rel) = path.strip_prefix(home) else { return false };
    let rel_s = rel.to_string_lossy();
    if KNOWN_CACHES.iter().any(|k| *k == rel_s) {
        return true;
    }
    let mut it = rel.components();
    matches!((it.next(), it.next(), it.next()), (Some(Component::Normal(a)), Some(Component::Normal(b)), None) if a == ".cache" && b.to_string_lossy().starts_with("kagent-") && b.len() > 7)
}

/// Dumps newer than this are kept unless named (7 days).
pub const DUMP_AGE_SECS: i64 = 7 * 86_400;

pub fn is_dump_name(name: &str) -> bool {
    name == "core" || name.starts_with("core.") || name.ends_with(".core") || name.ends_with(".crash")
}

/// A dump file may be removed when it is older than the age limit, or its exact path was named in
/// the approved call.
pub fn dump_deletable(path: &Path, mtime: i64, now: i64, named: &[PathBuf]) -> bool {
    named.iter().any(|n| n == path) || now - mtime >= DUMP_AGE_SECS
}

/// The item must exist, not be a symlink, and sit directly in `expected_parent` once both are resolved
/// (a symlink leading outside is never followed).
pub fn check_in_parent(path: &Path, expected_parent: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a symlink: not followed", path.display()));
    }
    let parent = path.parent().ok_or("no parent")?;
    let real_parent = std::fs::canonicalize(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let real_expected = std::fs::canonicalize(expected_parent).map_err(|e| format!("{}: {e}", expected_parent.display()))?;
    if real_parent != real_expected {
        return Err(format!("{} resolves outside {}", path.display(), expected_parent.display()));
    }
    Ok(())
}

/// `check_in_parent`, and the item with every folder on the way resolved must be under the resolved `home` (health.md section 6,
/// rule 6: a link is not followed out of the folder a fix names). The resolved path is what the fix then changes.
pub fn check_in_home(path: &Path, expected_parent: &Path, home: &Path) -> Result<PathBuf, String> {
    check_in_parent(path, expected_parent)?;
    let typed = path.to_str().ok_or_else(|| format!("{} is not a text path: not touched", path.display()))?;
    crate::tools::change::home::target(home, typed).map_err(|_| format!("{} leads outside your home folder (a folder on the way is a link): not followed", path.display()))
}

/// Programs that mean root: the health module runs none of them (it only shows them as text). Any word
/// of the command that is one of them refuses it, behind a wrapper (`nice`, `env`, `sh -c`) or not.
pub fn is_root_program(argv: &[String]) -> bool {
    const ROOT: &[&str] = &["sudo", "pkexec", "doas", "su", "run0", "sudo-rs"];
    argv.iter().flat_map(|a| a.split_whitespace()).any(|w| ROOT.contains(&w.rsplit('/').next().unwrap_or("")))
}

/// Whether a folder is held: any holder path is the folder or below it.
pub fn is_held(folder: &Path, holder_paths: &[(u32, PathBuf)]) -> Vec<u32> {
    let mut pids: Vec<u32> = holder_paths.iter().filter(|(_, p)| p.starts_with(folder)).map(|(pid, _)| *pid).collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftover_patterns_need_a_suffix_and_a_known_prefix() {
        assert_eq!(leftover_pattern("puppeteer_dev_chrome_profile-abc"), Some("puppeteer"));
        assert_eq!(leftover_pattern(".org.chromium.Chromium.x7"), Some("chromium"));
        assert_eq!(leftover_pattern("kagent-"), None, "the bare prefix is not a leftover");
        assert_eq!(leftover_pattern("ssh-XXXX"), None);
        assert_eq!(leftover_pattern("systemd-private-1"), None);
        assert_eq!(name_prefix("Temp-1234"), "Temp");
        assert_eq!(name_prefix("123"), "other");
    }

    #[test]
    fn only_the_known_caches_under_the_home_are_allowed() {
        let home = Path::new("/home/me");
        assert!(is_known_cache(home, Path::new("/home/me/.cache/thumbnails")));
        assert!(is_known_cache(home, Path::new("/home/me/.npm/_cacache")));
        assert!(is_known_cache(home, Path::new("/home/me/.cache/kagent-reader")));
        for no in ["/home/me/.cache", "/home/me", "/home/me/Documents", "/home/me/.local/share/Trash", "/home/me/.cache/thumbnails/../../Documents", "/home/me/.cache/kagent-", "/home/me/.cache/pip/x", "/etc/passwd", "/home/me2/.cache/pip", "rel/.cache/pip"] {
            assert!(!is_known_cache(home, Path::new(no)), "{no}");
        }
    }

    #[test]
    fn a_dump_newer_than_the_limit_needs_its_name() {
        let now = 1_000_000_000;
        let p = Path::new("/var/crash/_usr_bin_x.1000.crash");
        assert!(!dump_deletable(p, now - 3600, now, &[]));
        assert!(dump_deletable(p, now - 3600, now, &[p.to_path_buf()]), "named");
        assert!(!dump_deletable(p, now - 3600, now, &[PathBuf::from("/var/crash/other.crash")]), "another file named");
        assert!(dump_deletable(p, now - DUMP_AGE_SECS, now, &[]), "old enough");
        assert!(is_dump_name("core.1234") && is_dump_name("a.crash") && !is_dump_name("notes.txt"));
    }

    #[test]
    fn a_symlink_and_a_foreign_parent_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("x")).unwrap();
        std::fs::create_dir(out.path().join("victim")).unwrap();
        std::os::unix::fs::symlink(out.path().join("victim"), d.path().join("link")).unwrap();
        assert!(check_in_parent(&d.path().join("x"), d.path()).is_ok());
        assert!(check_in_parent(&d.path().join("link"), d.path()).unwrap_err().contains("symlink"));
        // the parent itself leads outside through a symlink
        std::os::unix::fs::symlink(out.path(), d.path().join("up")).unwrap();
        assert!(check_in_parent(&d.path().join("up/victim"), d.path()).unwrap_err().contains("outside"));
        assert!(check_in_parent(&d.path().join("nothing"), d.path()).is_err());
    }

    #[test]
    fn root_programs_are_recognised_behind_wrappers() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(is_root_program(&v(&["sudo", "rm"])));
        assert!(is_root_program(&v(&["/usr/bin/pkexec", "x"])));
        assert!(is_root_program(&v(&["nice", "-n", "19", "sudo", "x"])));
        assert!(is_root_program(&v(&["sh", "-c", "cd / && sudo rm -rf x"])));
        assert!(is_root_program(&v(&["env", "sudo", "x"])));
        assert!(!is_root_program(&v(&["systemctl", "--user", "reset-failed"])));
        assert!(!is_root_program(&[]));
    }

    #[test]
    fn a_folder_is_held_by_a_path_in_or_below_it() {
        let h = vec![(10, PathBuf::from("/tmp/a/b/c")), (11, PathBuf::from("/tmp/ab")), (12, PathBuf::from("/tmp/a"))];
        assert_eq!(is_held(Path::new("/tmp/a"), &h), vec![10, 12]);
        assert!(is_held(Path::new("/tmp/zz"), &h).is_empty());
    }
}
