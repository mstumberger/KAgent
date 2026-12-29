//! The `kubectl` KAgent runs (platform.md section 6, kubernetes.md section 4; security work): the system's own, found in the system's folders
//! or at the path the owner set, never through `PATH` and never installed by KAgent. The ENTRY is returned, not its resolved target. The
//! link of k3s is refused: started by a user who is not root, k3s unpacks its tools into `~/.rancher/k3s/data` and runs them from there, where
//! any program of the user can change them (from memory of k3s, not confirmed).

use std::path::{Path, PathBuf};

use super::trusted::{self, SYSTEM_DIRS};

/// The program k3s installs, which `kubectl` is a link to.
const K3S: &str = "k3s";

/// The kubectl to run, or the sentence that says why there is none. `setting` is `settings.kube.kubectl`: empty, or an absolute path.
pub fn find(setting: &str) -> Result<PathBuf, String> {
    let dirs: Vec<&Path> = SYSTEM_DIRS.iter().map(Path::new).collect();
    find_with(setting, &dirs, trusted::check)
}

/// `find` with the folders and the check given (a test's). One that stands alone is taken before the link of k3s, whatever folder it is in.
pub fn find_with(setting: &str, dirs: &[&Path], check: impl Fn(&Path) -> Result<PathBuf, String>) -> Result<PathBuf, String> {
    let setting = setting.trim();
    let candidates: Vec<PathBuf> = if setting.is_empty() {
        dirs.iter().map(|d| d.join("kubectl")).filter(|p| p.is_file()).collect()
    } else {
        let path = Path::new(setting);
        if !path.is_absolute() {
            return Err(format!("the kubectl of the settings is not an absolute path: {setting}"));
        }
        if !path.is_file() {
            return Err(format!("there is no kubectl at {setting}, the path of the settings"));
        }
        vec![path.to_path_buf()]
    };
    let mut of_k3s = None;
    for path in candidates {
        if check(&path)?.file_name().is_some_and(|n| n == K3S) {
            of_k3s.get_or_insert(path);
        } else {
            return Ok(path);
        }
    }
    Err(match of_k3s {
        Some(p) => format!("{} belongs to k3s, which would unpack its tools into your home folder and run them from there, where any program of yours could change them. The owner can install a kubectl that stands alone and is owned by root (the distribution's package, or kubernetes.io), or set the path of one in the settings (kube.kubectl)", p.display()),
        None => "kubectl is not installed in /usr/bin, /usr/local/bin or /bin. The owner installs it (the distribution's package or kubernetes.io) or sets its path in the settings".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::write_program;

    fn yes(p: &Path) -> Result<PathBuf, String> {
        std::fs::canonicalize(p).map_err(|e| e.to_string())
    }

    #[test]
    fn the_entry_is_returned_and_not_its_target() {
        let d = tempfile::tempdir().unwrap();
        write_program(d.path().join("kubectl-1.31"), "#!/bin/sh\n");
        std::os::unix::fs::symlink(d.path().join("kubectl-1.31"), d.path().join("kubectl")).unwrap();
        assert_eq!(find_with("", &[d.path()], yes).unwrap(), d.path().join("kubectl"));
        let set = d.path().join("kubectl").display().to_string();
        assert_eq!(find_with(&set, &[], yes).unwrap(), d.path().join("kubectl"));
    }

    /// The link of k3s would run a program from the user's own folder (kubernetes.md section 4); one that stands alone comes first.
    #[test]
    fn the_link_of_k3s_is_refused_and_a_standalone_one_is_preferred() {
        let d = tempfile::tempdir().unwrap();
        let (first, second) = (d.path().join("a"), d.path().join("b"));
        for dir in [&first, &second] {
            std::fs::create_dir(dir).unwrap();
        }
        write_program(first.join("k3s"), "#!/bin/sh\n");
        std::os::unix::fs::symlink("k3s", first.join("kubectl")).unwrap();
        let link = first.join("kubectl").display().to_string();
        for (setting, dirs) in [("", vec![first.as_path()]), (link.as_str(), vec![])] {
            let why = find_with(setting, &dirs, yes).unwrap_err();
            assert!(why.contains("k3s") && why.contains("install a kubectl that stands alone") && why.contains("settings"), "{why}");
        }
        write_program(second.join("kubectl"), "#!/bin/sh\n");
        assert_eq!(find_with("", &[&first, &second], yes).unwrap(), second.join("kubectl"));
        // An untrusted one is not hidden by a link of k3s behind it.
        assert!(find_with("", &[&second, &first], |p| if p.starts_with(&second) { Err("not trusted".into()) } else { yes(p) }).unwrap_err().contains("not trusted"));
    }

    #[test]
    fn a_program_of_the_user_is_refused_from_the_folders_and_from_the_setting() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("kubectl");
        write_program(&p, "#!/bin/sh\n");
        for (setting, dirs) in [("", vec![d.path()]), (p.to_str().unwrap(), vec![])] {
            let why = find_with(setting, &dirs, trusted::check).unwrap_err();
            assert!(why.contains("not trusted"), "{why}");
        }
    }

    #[test]
    fn a_missing_one_and_a_relative_path_say_so() {
        assert!(find_with("", &[], yes).unwrap_err().contains("not installed"));
        assert!(find_with("bin/kubectl", &[], yes).unwrap_err().contains("absolute"));
        assert!(find_with("/nonexistent/kubectl", &[], yes).unwrap_err().contains("there is no kubectl"));
    }
}
