//! A project's own Python environment (tools.md section 5; security review 3 of #309, security work): a `pip` or `python` run from a
//! virtual environment inside the conversation's project installs into that project, not onto the machine, and does not ask. The
//! project is the conversation's (`meta.project`), never a working folder the model names.

use std::path::Path;

use crate::safety::wide_search::normalise;

/// Where a line runs: the shell's working folder (`None`: not known, as for text typed into a terminal or a window) and the
/// conversation's project root (`None`: no project).
#[derive(Debug, Clone, Copy, Default)]
pub struct Place<'a> {
    pub cwd: Option<&'a str>,
    pub project: Option<&'a str>,
}

/// Whether the program word `written` is a `pip` or `python` of a virtual environment inside the project. All of: a known working
/// folder and project, no `cd`/`pushd`/`popd` in the line (`moved`), a path (a bare name is found on `PATH`), the path resolved lexically
/// against the working folder lies under the project root (neither `/` nor the home folder), and a folder between the program and the
/// root holds a `pyvenv.cfg` whose real location is under the root's real location too (a symlink out of the project is not inside).
pub fn project_env(written: &str, place: Place, moved: bool) -> bool {
    let (Some(cwd), Some(project)) = (place.cwd, place.project) else { return false };
    if moved || !written.contains('/') {
        return false;
    }
    let home = std::env::var("HOME").ok();
    let home = home.as_deref();
    let Some(root) = normalise(project, None, home) else { return false };
    if root == "/" || Some(root.as_str()) == home.map(|h| h.trim_end_matches('/')) {
        return false;
    }
    let Some(path) = normalise(written, Some(cwd), home) else { return false };
    let (root, path) = (Path::new(&root), Path::new(&path));
    if !path.starts_with(root) || path == root {
        return false;
    }
    let mut dir = path.parent();
    while let Some(d) = dir.filter(|d| d.starts_with(root)) {
        if d.join("pyvenv.cfg").is_file() {
            return match (std::fs::canonicalize(d), std::fs::canonicalize(root)) {
                (Ok(real), Ok(real_root)) => real.starts_with(real_root),
                _ => false,
            };
        }
        dir = d.parent();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_virtual_environment_under_the_conversations_project_counts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj");
        let venv = root.join(".venv");
        std::fs::create_dir_all(venv.join("bin")).unwrap();
        std::fs::write(venv.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
        std::fs::create_dir_all(root.join("tools/bin")).unwrap();
        let outside = dir.path().join("elsewhere/.venv");
        std::fs::create_dir_all(outside.join("bin")).unwrap();
        std::fs::write(outside.join("pyvenv.cfg"), "").unwrap();
        std::os::unix::fs::symlink(dir.path().join("elsewhere/.venv"), root.join("linked")).unwrap();
        let (r, o) = (root.display().to_string(), dir.path().join("elsewhere").display().to_string());
        fn place<'a>(cwd: &'a str, project: &'a str) -> Place<'a> {
            Place { cwd: Some(cwd), project: Some(project) }
        }
        assert!(project_env(".venv/bin/pip", place(&r, &r), false));
        assert!(project_env("./.venv/bin/python", place(&r, &r), false));
        assert!(project_env(&format!("{r}/.venv/bin/pip"), place("/tmp", &r), false), "an absolute path under the project, wherever the shell is");
        assert!(!project_env("tools/bin/pip", place(&r, &r), false), "no pyvenv.cfg: not an environment");
        assert!(!project_env("linked/bin/pip", place(&r, &r), false), "a symlinked environment that lives outside");
        assert!(!project_env(".venv/bin/pip", place(&o, &r), false), "a working folder outside the project: the path is not under it");
        assert!(!project_env(".venv/bin/pip", place(&r, &r), true), "a cd in the line");
        assert!(!project_env(".venv/bin/pip", Place { cwd: None, project: Some(&r) }, false), "no known working folder");
        assert!(!project_env(".venv/bin/pip", Place { cwd: Some(&r), project: None }, false), "no project");
        assert!(!project_env("pip", place(&r, &r), false), "a bare name is found on PATH");
        assert!(!project_env("./pip3", Place { cwd: Some("/usr/bin"), project: Some("/usr/bin") }, false) || !Path::new("/usr/bin/pyvenv.cfg").exists());
    }
}
