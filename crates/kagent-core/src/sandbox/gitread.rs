//! git reading a repository nobody vouched for (security-checks.md section 16.1, security work): inside `bwrap` with no network and no
//! home folder, the repository bound read-only, on top of the hardened argv of `gitsafe`. Without a working `bwrap` nothing is started.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::{outer_env, scoped_as, short_id, speech, strict, system_args, Probe};
use crate::gitsafe;

/// Flags before the subcommand, on top of `gitsafe`'s: no replaced objects, no attributes file named by the configuration, no file
/// below 512 MiB taken for binary by its size nor by the repository's own configuration, no commit graph (a file that can name other parents than the commits do), and at most
/// 1 GiB of packs mapped at a time, so a large history fits the memory limit.
const PRE: [&str; 11] = ["--no-replace-objects", "-c", "core.attributesFile=/dev/null", "-c", "core.bigFileThreshold=512m", "-c", "core.commitGraph=false", "-c", "core.packedGitLimit=1g", "-c", "diff.default.binary=auto"];
/// An empty folder of the sandbox. `git log` runs in it, as its work tree and without an index: git then finds no `.gitattributes`, where
/// it looks for them in the work tree and the index. This works with every git.
const EMPTY: &str = "/kagent-empty";
/// The object id of the empty tree: as the source of attributes, no `.gitattributes` of the repository is read. Git before 2.41 ignores
/// it, so `EMPTY` does not rely on it.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// The same tree in a repository with SHA-256 object names; git refuses the name of the other kind.
const EMPTY_TREE_SHA256: &str = "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321";
/// The cpu seconds of one call.
const CPU_SECONDS: u64 = 125;
/// The memory and the processes of one call, by its own systemd scope.
const MEMORY_MB: u32 = 2048;
const TASKS_MAX: u32 = 64;
/// Without a scope: the address space of each process (4 GiB; more than the scope, because mapped packs count here).
const ADDRESS_SPACE: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// No proven `bwrap`, or no `prlimit`.
    NoSandbox,
    /// The repository's git folder is not one KAgent runs git in.
    Repository,
}

/// What a call runs in: the probed sandbox and `prlimit` of this machine.
#[derive(Debug, Clone)]
pub struct Boxed {
    pub probe: Probe,
    pub prlimit: Option<PathBuf>,
    /// The repository names its objects by SHA-256.
    pub sha256: bool,
}

/// `prlimit` of this machine, by absolute path.
pub fn prlimit() -> Option<PathBuf> {
    speech::prlimit()
}

/// The git folders of `dir` to show beside it, and the folders of them to hide: `info`, whose files can hide a change (`attributes`) or
/// a commit (`grafts`). One that is no real folder cannot be covered, so the repository is refused. A `.git` that is a folder lies inside `dir`; a file
/// (a linked worktree, a submodule) names one that `gitsafe::gitdir_problem` has accepted.
fn folders(dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), Refused> {
    let dotgit = dir.join(".git");
    let mut bound = Vec::new();
    let mut own = vec![dotgit.clone()];
    if std::fs::symlink_metadata(&dotgit).is_ok_and(|m| m.is_file()) {
        let text = std::fs::read_to_string(&dotgit).unwrap_or_default();
        let named = text.lines().next().and_then(|l| l.strip_prefix("gitdir:")).map(str::trim);
        if let Some(gitdir) = named.and_then(|n| std::fs::canonicalize(dir.join(n)).ok()) {
            let common = gitdir.parent().filter(|p| p.file_name().is_some_and(|n| n == "worktrees")).and_then(Path::parent);
            bound.push(common.unwrap_or(&gitdir).to_path_buf());
            own = vec![gitdir.clone()];
            own.extend(common.map(Path::to_path_buf));
        }
    }
    let mut hidden = Vec::new();
    for info in own.iter().map(|g| g.join("info")) {
        match std::fs::symlink_metadata(&info) {
            Ok(m) if m.is_dir() => hidden.push(info),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(Refused::Repository),
        }
    }
    Ok((bound, hidden))
}

/// The whole command line (pure but for the look at the git folders): `bwrap ... -- prlimit ... -- git -C <dir> ...`. Without a
/// `scope` around it, `prlimit` bounds the memory. `apart`: git's work tree is the folder `EMPTY`, and it has no index.
pub fn command_line(dir: &Path, prlimit: &Path, scope: bool, sha256: bool, apart: bool, git: &[String]) -> Result<Vec<String>, Refused> {
    let s = |x: &str| x.to_string();
    let mut a: Vec<String> = ["bwrap", "--unshare-user", "--unshare-ipc", "--unshare-pid", "--unshare-net", "--unshare-uts", "--unshare-cgroup-try", "--die-with-parent", "--new-session", "--clearenv"].iter().map(|x| s(x)).collect();
    a.extend(system_args());
    a.extend([s("--proc"), s("/proc"), s("--dev"), s("/dev"), s("--tmpfs"), s("/tmp")]);
    let (bound, hidden) = folders(dir)?;
    for p in std::iter::once(dir.to_path_buf()).chain(bound) {
        let p = p.display().to_string();
        a.extend([s("--ro-bind"), p.clone(), p]);
    }
    for p in hidden {
        let p = p.display().to_string();
        a.extend([s("--tmpfs"), p.clone(), s("--remount-ro"), p]);
    }
    if apart {
        a.extend([s("--dir"), s(EMPTY)]);
    }
    a.extend([s("--remount-ro"), s("/"), s("--chdir"), s("/")]);
    let ceiling = dir.parent().unwrap_or(dir).display().to_string();
    let env = [("PATH", "/usr/bin:/bin"), ("HOME", "/tmp"), ("LANG", "C.UTF-8"), ("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_ATTR_NOSYSTEM", "1"), ("GIT_ATTR_SOURCE", if sha256 { EMPTY_TREE_SHA256 } else { EMPTY_TREE }), ("GIT_OPTIONAL_LOCKS", "0"), ("GIT_TERMINAL_PROMPT", "0"), ("GIT_NO_LAZY_FETCH", "1"), ("GIT_CEILING_DIRECTORIES", ceiling.as_str())];
    for (k, v) in env {
        a.extend([s("--setenv"), s(k), s(v)]);
    }
    if apart {
        let own = [("GIT_DIR", dir.join(".git").display().to_string()), ("GIT_WORK_TREE", s(EMPTY)), ("GIT_INDEX_FILE", format!("{EMPTY}/index"))];
        for (k, v) in own {
            a.extend([s("--setenv"), s(k), v]);
        }
    }
    a.push(s("--"));
    a.extend([prlimit.display().to_string(), format!("--cpu={CPU_SECONDS}"), s("--core=0"), s("--nofile=4096")]);
    if !scope {
        a.push(format!("--as={ADDRESS_SPACE}"));
    }
    a.push(s("--"));
    a.extend(git.iter().cloned());
    Ok(a)
}

/// `git <sub> <args>` in `dir` inside the sandbox, its standard output piped and its error output dropped (it may quote the
/// repository). The child and everything in its namespaces die when the handle is dropped.
pub fn command(boxed: &Boxed, dir: &Path, sub: &str, args: &[&str]) -> Result<tokio::process::Command, Refused> {
    strict(&boxed.probe).map_err(|_| Refused::NoSandbox)?;
    let prlimit = boxed.prlimit.as_deref().ok_or(Refused::NoSandbox)?;
    // The one call that reads content; the others give names, and need the index.
    let apart = sub == "log";
    let mut pre = PRE.to_vec();
    if apart {
        pre.extend(["-C", EMPTY]);
    }
    let git = gitsafe::argv(dir, &pre, sub, args).map_err(|_| Refused::Repository)?;
    let scope = boxed.probe.scope;
    let mut argv = command_line(dir, prlimit, scope, boxed.sha256, apart, &git)?;
    if scope {
        argv = scoped_as(argv, &format!("kagent-seccheck-{}", short_id()), "KAgent code check", MEMORY_MB, TASKS_MAX);
    }
    crate::footprint::note_spawn("git");
    let mut c = tokio::process::Command::new(&argv[0]);
    c.args(&argv[1..]).env_clear().envs(outer_env()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0).kill_on_drop(true);
    Ok(c)
}

#[cfg(test)]
#[path = "tests_gitread.rs"]
mod tests;
