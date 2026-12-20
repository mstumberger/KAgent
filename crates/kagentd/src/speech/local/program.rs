//! The program of a local speech engine, checked before every run (local-speech.md section 4, security work). KAgent never downloads
//! or builds it: the owner installs it and types its absolute path. Every link on the way is followed hop by hop (at most `MAX_HOPS`):
//! each link is the user's or root's, and the folder chain of each hop, every folder up to `/`, is the user's or root's and not writable
//! by group or others (a world-writable folder only with the sticky bit, and then the next step on the path must be the user's or
//! root's). The file at the end is a regular executable file, the user's or root's, not writable by group or others. For Piper the
//! environment's `pyvenv.cfg` and its `piper*` packages pass the same owner and write rules. The folders shown to the sandbox read-only
//! (the program's root: the parent of a `bin` folder, else its own folder) pass the grant rules of the sandbox (never `/`, the home
//! folder, KAgent's folders, `~/.ssh`...).

use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use kagent_core::sandbox::grants::{check_grant, uid, Forbidden};

/// System folders the sandbox shows read-only anyway: a program there needs no folder of its own.
const SYSTEM: [&str; 5] = ["/usr", "/bin", "/sbin", "/lib", "/lib64"];
/// The links followed from the typed path to the file.
pub const MAX_HOPS: usize = 8;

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

/// The owner and write rules of one file or folder: the user's or root's, and not writable by group or others.
fn steady(path: &Path, meta: &std::fs::Metadata) -> Result<(), String> {
    if !owned_ok(meta.uid()) {
        return Err(format!("{} is neither yours nor root's", path.display()));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(format!("{} can be changed by other users (group or others may write it)", path.display()));
    }
    Ok(())
}

/// Every folder from `/` down to the real path of `dir`: the user's or root's, not writable by group or others. A folder with the sticky
/// bit (as `/tmp`) may be world-writable when the next step on the path is the user's or root's: no one else can replace it there.
fn chain_of(dir: &Path) -> Result<(), String> {
    let real = std::fs::canonicalize(dir).map_err(|_| format!("{} does not exist", dir.display()))?;
    let steps: Vec<PathBuf> = real.ancestors().map(Path::to_path_buf).collect::<Vec<_>>().into_iter().rev().collect();
    for (i, folder) in steps.iter().enumerate() {
        let m = std::fs::metadata(folder).map_err(|_| format!("{} cannot be read", folder.display()))?;
        if !owned_ok(m.uid()) {
            return Err(format!("{} is neither yours nor root's: a program under it could be swapped", folder.display()));
        }
        if m.mode() & 0o022 != 0 {
            let next_ok = steps.get(i + 1).and_then(|n| std::fs::symlink_metadata(n).ok()).is_some_and(|n| owned_ok(n.uid()));
            if m.mode() & 0o1000 == 0 || !next_ok {
                return Err(format!("{} can be written by other users: a program under it could be swapped", folder.display()));
            }
        }
    }
    Ok(())
}

/// The folder chain of `dir` as typed (any link on its way is the user's or root's, and the folder holding the link passes `chain_of`
/// too), then the chain of its real path.
fn folders_of(dir: &Path) -> Result<(), String> {
    let mut at = PathBuf::from("/");
    for c in dir.components() {
        match c {
            Component::RootDir => continue,
            Component::Normal(n) => at.push(n),
            Component::ParentDir => at.push(".."),
            _ => continue,
        }
        let m = std::fs::symlink_metadata(&at).map_err(|_| format!("{} does not exist", at.display()))?;
        if m.file_type().is_symlink() {
            if !owned_ok(m.uid()) {
                return Err(format!("{} is a link that is neither yours nor root's", at.display()));
            }
            chain_of(at.parent().unwrap_or(Path::new("/")))?;
        }
    }
    chain_of(dir)
}

/// Check the program the owner typed for `what` (its name, for the sentences). `python`: the program is the `python3` of Piper's
/// environment, whose `pyvenv.cfg` and `piper*` packages are checked too.
pub fn check(typed: &str, what: &str, forbidden: &Forbidden, python: bool) -> Result<Program, String> {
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
    // Hop by hop: each link the user's or root's, each hop's folders steady.
    let mut at = path.clone();
    let mut hops = 0;
    loop {
        folders_of(at.parent().ok_or_else(|| format!("'{}' has no folder", at.display()))?)?;
        let link = std::fs::symlink_metadata(&at).map_err(|_| format!("'{}' does not exist", at.display()))?;
        if !link.file_type().is_symlink() {
            break;
        }
        if !owned_ok(link.uid()) {
            return Err(format!("'{}' is a link that is neither yours nor root's", at.display()));
        }
        hops += 1;
        if hops > MAX_HOPS {
            return Err(format!("'{typed}' goes through more than {MAX_HOPS} links"));
        }
        let to = std::fs::read_link(&at).map_err(|_| format!("'{}' cannot be read", at.display()))?;
        at = if to.is_absolute() { to } else { at.parent().unwrap_or(Path::new("/")).join(to) };
    }
    let meta = std::fs::metadata(&at).map_err(|_| format!("'{typed}' points to nothing"))?;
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
    let target = std::fs::canonicalize(&at).map_err(|_| format!("'{typed}' points to nothing"))?;
    if python {
        if let Some(root) = root_of(&path) {
            environment(&root)?;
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

/// Piper's environment (the root of its `python3`): `pyvenv.cfg`; the package folders `lib` and `lib64` (a link among them: the link the
/// user's or root's and every folder of its real path), each `python*` folder in them and its `site-packages`; in each `site-packages`
/// every `*.pth` file, every entry named `piper*` and the files directly inside one. All pass the owner and write rules (security
/// reviews 1 and 2): no one else can rename Piper away after the check or plant a `.pth` file. What else Python loads from the
/// environment is not checked (section 10).
fn environment(root: &Path) -> Result<(), String> {
    let cfg = root.join("pyvenv.cfg");
    if let Ok(m) = std::fs::symlink_metadata(&cfg) {
        steady(&cfg, &m)?;
    }
    let mut seen = Vec::new();
    for name in ["lib", "lib64"] {
        let lib = root.join(name);
        if !folder_ok(&lib)? {
            continue;
        }
        let real = std::fs::canonicalize(&lib).map_err(|_| format!("{} cannot be read", lib.display()))?;
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        for py in std::fs::read_dir(&lib).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("python")) {
            if !folder_ok(&py.path())? {
                continue;
            }
            let packages = py.path().join("site-packages");
            if !folder_ok(&packages)? {
                continue;
            }
            for p in std::fs::read_dir(&packages).into_iter().flatten().flatten() {
                let name = p.file_name().to_string_lossy().into_owned();
                let Ok(m) = std::fs::symlink_metadata(p.path()) else { continue };
                if name.ends_with(".pth") {
                    steady(&p.path(), &m)?;
                }
                if !name.starts_with("piper") {
                    continue;
                }
                steady(&p.path(), &m)?;
                if m.is_dir() {
                    for inner in std::fs::read_dir(p.path()).into_iter().flatten().flatten() {
                        if let Ok(im) = std::fs::symlink_metadata(inner.path()) {
                            steady(&inner.path(), &im)?;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// A folder of Piper's environment: missing is `false`; a real folder passes the owner and write rules; a link is the user's or root's
/// and every folder of its real path passes `chain_of`; anything else is refused.
fn folder_ok(path: &Path) -> Result<bool, String> {
    let Ok(m) = std::fs::symlink_metadata(path) else { return Ok(false) };
    if m.file_type().is_symlink() {
        if !owned_ok(m.uid()) {
            return Err(format!("{} is a link that is neither yours nor root's", path.display()));
        }
        chain_of(path)?;
        return Ok(std::fs::metadata(path).is_ok_and(|t| t.is_dir()));
    }
    if !m.is_dir() {
        return Ok(false);
    }
    steady(path, &m)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(p: &Path, m: u32) {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    }

    /// The folders the tests make are 0755 whatever the umask (a group-writable folder is refused now).
    fn dirs(p: &Path) {
        std::fs::create_dir_all(p).unwrap();
        let mut at = p.to_path_buf();
        while at != std::env::temp_dir() && at.file_name().is_some_and(|n| !n.to_string_lossy().starts_with(".tmp")) {
            mode(&at, 0o755);
            at = at.parent().unwrap().to_path_buf();
        }
    }

    fn make(path: &Path, m: u32) {
        dirs(path.parent().unwrap());
        kagent_core::testkit::write_program(path, "#!/bin/sh\necho hi\n");
        mode(path, m);
    }

    fn rig() -> (tempfile::TempDir, PathBuf, Forbidden) {
        let dir = tempfile::tempdir().unwrap();
        // The temporary folder is made with the umask (group-writable here): the user's only, as a real install folder would be.
        mode(dir.path(), 0o700);
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let home = base.join("home/me");
        let kagent = home.join(".local/share/kagent");
        dirs(&kagent);
        let f = Forbidden::new(&home, std::slice::from_ref(&kagent));
        (dir, home, f)
    }

    #[test]
    fn a_program_the_owner_installed_passes_and_shows_its_root_only() {
        let (_d, home, f) = rig();
        let prog = home.join("opt/whisper/bin/whisper-cli");
        make(&prog, 0o755);
        let p = check(&prog.display().to_string(), "whisper.cpp", &f, false).unwrap();
        assert_eq!(p.binds, [home.join("opt/whisper")], "the parent of bin, nothing more");
        // A virtual environment's python3 is a link to the system's: the environment is shown, the system needs nothing.
        let venv = home.join("piper-env/bin");
        dirs(&venv);
        std::os::unix::fs::symlink("/bin/sh", venv.join("python3")).unwrap();
        let p = check(&venv.join("python3").display().to_string(), "Piper", &f, true).unwrap();
        assert_eq!(p.binds, [home.join("piper-env")]);
        assert!(check("/usr/bin/env", "x", &f, false).unwrap().binds.is_empty(), "a system program needs no folder");
    }

    #[test]
    fn a_program_that_others_could_change_or_that_shows_too_much_is_refused() {
        let (_d, home, f) = rig();
        let case = |rel: &str, m: u32| {
            let p = home.join(rel);
            make(&p, m);
            check(&p.display().to_string(), "w", &f, false).unwrap_err()
        };
        assert!(case("a/bin/w1", 0o777).contains("other users"), "world-writable");
        assert!(case("b/bin/w2", 0o775).contains("other users"), "group-writable");
        assert!(case("c/bin/w3", 0o644).contains("not executable"));
        assert!(case("bin/w4", 0o755).contains("cannot be shown"), "its root is the home folder itself");
        assert!(case("w5", 0o755).contains("cannot be shown"), "a program in the home folder shows the home folder");
        assert!(case(".local/share/kagent/bin/w6", 0o755).contains("cannot be shown"), "KAgent's own folder");
        let open = home.join("open/bin");
        make(&open.join("w7"), 0o755);
        mode(&open, 0o777);
        assert!(check(&open.join("w7").display().to_string(), "w", &f, false).unwrap_err().contains("written by other users"));
        std::os::unix::fs::symlink(home.join("a"), home.join("linked")).unwrap();
        assert!(check(&home.join("linked/bin/w1").display().to_string(), "w", &f, false).unwrap_err().contains("symlinked folder"));
        for bad in ["", "whisper-cli", "./w", "~/w"] {
            assert!(check(bad, "w", &f, false).is_err(), "{bad}");
        }
        assert!(check(&home.join("nothing/bin/x").display().to_string(), "w", &f, false).is_err());
        let d = home.join("adir/bin/dir");
        dirs(&d);
        assert!(check(&d.display().to_string(), "w", &f, false).unwrap_err().contains("not a regular file"));
    }

    /// SHOULD 2 of the first security review: the whole folder chain, not only the program's own folder.
    #[test]
    fn a_group_writable_folder_anywhere_above_the_program_is_refused() {
        let (_d, home, f) = rig();
        let prog = home.join("tools/whisper/bin/whisper-cli");
        make(&prog, 0o755);
        assert!(check(&prog.display().to_string(), "w", &f, false).is_ok());
        mode(&home.join("tools"), 0o775);
        let e = check(&prog.display().to_string(), "w", &f, false).unwrap_err();
        assert!(e.contains("tools") && e.contains("other users"), "{e}");
        mode(&home.join("tools"), 0o755);
        mode(&home.join("tools/whisper/bin"), 0o770);
        assert!(check(&prog.display().to_string(), "w", &f, false).unwrap_err().contains("other users"), "the program's own folder: group too");
    }

    /// SHOULD 3: a link in the middle of the way is checked like the first one, and its folder too.
    #[test]
    fn every_hop_of_a_chain_of_links_is_checked() {
        let (_d, home, f) = rig();
        let real = home.join("real/bin/whisper-cli");
        make(&real, 0o755);
        let mid = home.join("mid/bin");
        dirs(&mid);
        std::os::unix::fs::symlink(&real, mid.join("whisper-cli")).unwrap();
        let first = home.join("first/bin");
        dirs(&first);
        std::os::unix::fs::symlink(mid.join("whisper-cli"), first.join("whisper-cli")).unwrap();
        let typed = first.join("whisper-cli").display().to_string();
        assert!(check(&typed, "w", &f, false).is_ok());
        mode(&mid, 0o775);
        let e = check(&typed, "w", &f, false).unwrap_err();
        assert!(e.contains("mid") && e.contains("other users"), "the middle hop's folder: {e}");
        mode(&mid, 0o755);
        // A loop of links ends at the cap.
        let l = home.join("loop/bin");
        dirs(&l);
        std::os::unix::fs::symlink(l.join("b"), l.join("a")).unwrap();
        std::os::unix::fs::symlink(l.join("a"), l.join("b")).unwrap();
        assert!(check(&l.join("a").display().to_string(), "w", &f, false).unwrap_err().contains("more than 8 links"));
    }

    /// SHOULD 4: Piper's environment, `pyvenv.cfg` and its `piper*` packages.
    #[test]
    fn a_piper_environment_others_could_change_is_refused() {
        let (_d, home, f) = rig();
        let env = home.join("piper-env");
        dirs(&env.join("bin"));
        std::os::unix::fs::symlink("/bin/sh", env.join("bin/python3")).unwrap();
        std::fs::write(env.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
        mode(&env.join("pyvenv.cfg"), 0o644);
        let pkg = env.join("lib/python3.12/site-packages/piper");
        dirs(&pkg);
        std::fs::write(pkg.join("__main__.py"), "").unwrap();
        mode(&pkg.join("__main__.py"), 0o644);
        let typed = env.join("bin/python3").display().to_string();
        assert!(check(&typed, "Piper", &f, true).is_ok());
        mode(&pkg.join("__main__.py"), 0o666);
        assert!(check(&typed, "Piper", &f, true).unwrap_err().contains("__main__.py"));
        assert!(check(&typed, "whisper", &f, false).is_ok(), "only Piper's program is a Python environment");
        mode(&pkg.join("__main__.py"), 0o644);
        mode(&env.join("pyvenv.cfg"), 0o664);
        assert!(check(&typed, "Piper", &f, true).unwrap_err().contains("pyvenv.cfg"));
        mode(&env.join("pyvenv.cfg"), 0o644);
        // Security review 2, S1: the package folders above Piper, a .pth file, a real lib64 and a lib that is a link.
        let site = env.join("lib/python3.12/site-packages");
        for (folder, name) in [(env.join("lib"), "/lib"), (env.join("lib/python3.12"), "python3.12"), (site.clone(), "site-packages")] {
            mode(&folder, 0o775);
            assert!(check(&typed, "Piper", &f, true).unwrap_err().contains(name), "{name}");
            mode(&folder, 0o755);
        }
        std::fs::write(site.join("evil.pth"), "import os").unwrap();
        mode(&site.join("evil.pth"), 0o664);
        assert!(check(&typed, "Piper", &f, true).unwrap_err().contains("evil.pth"));
        mode(&site.join("evil.pth"), 0o644);
        assert!(check(&typed, "Piper", &f, true).is_ok());
        let other = env.join("lib64/python3.12/site-packages");
        dirs(&other);
        mode(&other, 0o777);
        assert!(check(&typed, "Piper", &f, true).unwrap_err().contains("lib64"), "a real lib64 is looked at too");
        std::fs::remove_dir_all(env.join("lib64")).unwrap();
        // A lib that is a link: every folder of its real path is checked.
        let real = home.join("shared-lib");
        std::fs::rename(env.join("lib"), &real).unwrap();
        std::os::unix::fs::symlink(&real, env.join("lib")).unwrap();
        assert!(check(&typed, "Piper", &f, true).is_ok());
        mode(&real, 0o775);
        assert!(check(&typed, "Piper", &f, true).unwrap_err().contains("shared-lib"));
    }
}
