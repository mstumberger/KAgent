//! The `kubectl` KAgent runs (platform.md section 6, kubernetes.md section 4; security work): the system's own, found in the system's folders
//! or at the path the owner set, never through `PATH` and never installed by KAgent. The ENTRY is returned, not its resolved target: k3s
//! installs `/usr/local/bin/kubectl` as a link to its own program, which acts as kubectl by the name it is started with.

use std::path::{Path, PathBuf};

use super::trusted::{self, Found, SYSTEM_DIRS};

/// The kubectl to run, or the sentence that says why there is none. `setting` is `settings.kube.kubectl`: empty, or an absolute path.
pub fn find(setting: &str) -> Result<PathBuf, String> {
    let dirs: Vec<&Path> = SYSTEM_DIRS.iter().map(Path::new).collect();
    find_with(setting, &dirs, trusted::check)
}

/// `find` with the folders and the check given (a test's).
pub fn find_with(setting: &str, dirs: &[&Path], check: impl Fn(&Path) -> Result<PathBuf, String>) -> Result<PathBuf, String> {
    let setting = setting.trim();
    let found = if setting.is_empty() {
        trusted::find_by(dirs, "kubectl", check)
    } else {
        let path = Path::new(setting);
        if !path.is_absolute() {
            return Err(format!("the kubectl of the settings is not an absolute path: {setting}"));
        }
        match path.is_file() {
            false => return Err(format!("there is no kubectl at {setting}, the path of the settings")),
            true => match check(path) {
                Ok(_) => Found::Trusted(path.to_path_buf()),
                Err(why) => Found::Untrusted(why),
            },
        }
    };
    match found {
        Found::Trusted(p) => Ok(p),
        Found::Untrusted(why) => Err(why),
        Found::Missing => Err("kubectl is not installed in /usr/bin, /usr/local/bin or /bin. The owner installs it (the distribution's package, k3s or kubernetes.io) or sets its path in the settings".into()),
    }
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
        write_program(d.path().join("k3s"), "#!/bin/sh\n");
        std::os::unix::fs::symlink(d.path().join("k3s"), d.path().join("kubectl")).unwrap();
        assert_eq!(find_with("", &[d.path()], yes).unwrap(), d.path().join("kubectl"));
        let set = d.path().join("kubectl").display().to_string();
        assert_eq!(find_with(&set, &[], yes).unwrap(), d.path().join("kubectl"));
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
