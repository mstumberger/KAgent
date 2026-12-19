//! The program of a local speech engine, checked before every run (local-speech.md section 4, security work). KAgent never downloads
//! or builds it: the owner installs it and types its absolute path. The file (a symlink is followed only when the link is the user's or
//! root's) must be a regular executable file, the user's or root's, not writable by group or others, in a folder others cannot write to;
//! the folders shown to the sandbox read-only (the program's root: the parent of a `bin` folder, else its own folder) pass the grant rules
//! of the sandbox (never `/`, the home folder, KAgent's folders, `~/.ssh`...).

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use kagent_core::sandbox::grants::{check_grant, uid, Forbidden};

/// System folders the sandbox shows read-only anyway: a program there needs no folder of its own.
const SYSTEM: [&str; 5] = ["/usr", "/bin", "/sbin", "/lib", "/lib64"];

/// A program that passed the checks: what to start and which folders to show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub path: PathBuf,
    pub binds: Vec<PathBuf>,
}

fn owned_ok(uid_of: u32) -> bool {
    uid_of == uid() || uid_of == 0
}

/// The folder shown for a program file: the parent of its `bin` folder, else its own folder.
fn root_of(file: &Path) -> Option<PathBuf> {
    let dir = file.parent()?;
    Some(if dir.file_name().is_some_and(|n| n == "bin") { dir.parent()?.to_path_buf() } else { dir.to_path_buf() })
}

/// Check the program the owner typed for `what` (its name, for the sentences).
pub fn check(typed: &str, what: &str, forbidden: &Forbidden) -> Result<Program, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(format!("no program is set: install {what} and type its absolute path"));
    }
    let path = PathBuf::from(typed);
    if !path.is_absolute() || typed.chars().any(char::is_control) {
        return Err(format!("'{typed}' is not an absolute path"));
    }
    let dir = path.parent().ok_or_else(|| format!("'{typed}' has no folder"))?;
    let real_dir = std::fs::canonicalize(dir).map_err(|_| format!("the folder of '{typed}' does not exist"))?;
    if real_dir != dir {
        return Err(format!("'{typed}' goes through a symlinked folder: type its real path ({})", real_dir.display()));
    }
    let link = std::fs::symlink_metadata(&path).map_err(|_| format!("'{typed}' does not exist"))?;
    if link.file_type().is_symlink() && !owned_ok(link.uid()) {
        return Err(format!("'{typed}' is a link that is neither yours nor root's"));
    }
    let meta = std::fs::metadata(&path).map_err(|_| format!("'{typed}' points to nothing"))?;
    if !meta.is_file() {
        return Err(format!("'{typed}' is not a regular file"));
    }
    if meta.mode() & 0o111 == 0 {
        return Err(format!("'{typed}' is not executable"));
    }
    if !owned_ok(meta.uid()) {
        return Err(format!("'{typed}' is neither yours nor root's"));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(format!("'{typed}' can be changed by other users (group or others may write it)"));
    }
    let target = std::fs::canonicalize(&path).map_err(|_| format!("'{typed}' points to nothing"))?;
    for folder in [dir.to_path_buf(), target.parent().map(Path::to_path_buf).unwrap_or_default()] {
        let m = std::fs::metadata(&folder).map_err(|_| format!("{} cannot be read", folder.display()))?;
        if m.mode() & 0o002 != 0 {
            return Err(format!("{} can be written by anyone: a program there could be swapped", folder.display()));
        }
    }
    let mut binds = Vec::new();
    for file in [path.clone(), target] {
        let Some(root) = root_of(&file) else { continue };
        if SYSTEM.iter().any(|s| root.starts_with(s)) {
            continue;
        }
        let shown = check_grant(&root.display().to_string(), None, forbidden).map_err(|why| format!("the folder of {what} cannot be shown to the sandbox: {why}"))?;
        if !binds.contains(&shown) {
            binds.push(shown);
        }
    }
    Ok(Program { path, binds })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn make(path: &Path, mode: u32) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\necho hi\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_program_the_owner_installed_passes_and_shows_its_root_only() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let home = base.join("home/me");
        std::fs::create_dir_all(&home).unwrap();
        let f = Forbidden::new(&home, &[home.join(".local/share/kagent")]);
        let prog = home.join("opt/whisper/bin/whisper-cli");
        make(&prog, 0o755);
        let p = check(&prog.display().to_string(), "whisper.cpp", &f).unwrap();
        assert_eq!(p.binds, [home.join("opt/whisper")], "the parent of bin, nothing more");
        // A virtual environment's python3 is a link to the system's: the environment is shown, the system needs nothing.
        let venv = home.join("piper-env/bin");
        std::fs::create_dir_all(&venv).unwrap();
        std::os::unix::fs::symlink("/bin/sh", venv.join("python3")).unwrap();
        let p = check(&venv.join("python3").display().to_string(), "Piper", &f).unwrap();
        assert_eq!(p.binds, [home.join("piper-env")]);
        assert!(check("/usr/bin/env", "x", &f).unwrap().binds.is_empty(), "a system program needs no folder");
    }

    #[test]
    fn a_program_that_others_could_change_or_that_shows_too_much_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let home = base.join("home/me");
        let kagent = home.join(".local/share/kagent");
        std::fs::create_dir_all(&kagent).unwrap();
        let f = Forbidden::new(&home, std::slice::from_ref(&kagent));
        let case = |rel: &str, mode: u32| {
            let p = home.join(rel);
            make(&p, mode);
            check(&p.display().to_string(), "w", &f).unwrap_err()
        };
        assert!(case("a/bin/w1", 0o777).contains("other users"), "world-writable");
        assert!(case("b/bin/w2", 0o775).contains("other users"), "group-writable");
        assert!(case("c/bin/w3", 0o644).contains("not executable"));
        assert!(case("bin/w4", 0o755).contains("cannot be shown"), "its root is the home folder itself");
        assert!(case("w5", 0o755).contains("cannot be shown"), "a program in the home folder shows the home folder");
        assert!(case(".local/share/kagent/bin/w6", 0o755).contains("cannot be shown"), "KAgent's own folder");
        let open = home.join("open/bin");
        make(&open.join("w7"), 0o755);
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(check(&open.join("w7").display().to_string(), "w", &f).unwrap_err().contains("written by anyone"));
        std::os::unix::fs::symlink(home.join("a"), home.join("linked")).unwrap();
        assert!(check(&home.join("linked/bin/w1").display().to_string(), "w", &f).unwrap_err().contains("symlinked folder"));
        for bad in ["", "whisper-cli", "./w", "~/w"] {
            assert!(check(bad, "w", &f).is_err(), "{bad}");
        }
        assert!(check(&home.join("nothing/bin/x").display().to_string(), "w", &f).is_err());
        let d = home.join("adir/bin/dir");
        std::fs::create_dir_all(&d).unwrap();
        assert!(check(&d.display().to_string(), "w", &f).unwrap_err().contains("not a regular file"));
    }
}
