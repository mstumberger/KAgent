//! git reading a repository nobody vouched for (security-checks.md section 16.1, security work): inside `bwrap` with no network and no
//! home folder, the repository bound read-only, on top of the hardened argv of `gitsafe`. Without a working `bwrap` nothing is started.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::{outer_env, speech, strict, system_args, Probe};
use crate::gitsafe;

/// Flags before the subcommand, on top of `gitsafe`'s: no replaced objects, no attributes file named by the configuration, and no file
/// below 512 MiB taken for binary by its size.
const PRE: [&str; 5] = ["--no-replace-objects", "-c", "core.attributesFile=/dev/null", "-c", "core.bigFileThreshold=512m"];
/// The object id of the empty tree: as the source of attributes, no `.gitattributes` of the repository is read.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// The cpu seconds of one call.
const CPU_SECONDS: u64 = 125;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// No proven `bwrap`, or no `prlimit`.
    NoSandbox,
    /// The repository's git folder is not one KAgent runs git in.
    Repository,
}

/// The git folders of `dir` to show beside it, and the folders of them to hide. A `.git` that is a folder lies inside `dir`; a file
/// (a linked worktree, a submodule) names one that `gitsafe::gitdir_problem` has accepted.
fn folders(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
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
    let hidden = own.iter().map(|g| g.join("info")).filter(|i| std::fs::symlink_metadata(i).is_ok_and(|m| m.is_dir())).collect();
    (bound, hidden)
}

/// The whole command line (pure but for the look at the git folders): `bwrap ... -- prlimit ... -- git -C <dir> ...`.
pub fn command_line(dir: &Path, prlimit: &Path, git: &[String]) -> Vec<String> {
    let s = |x: &str| x.to_string();
    let mut a: Vec<String> = ["bwrap", "--unshare-user", "--unshare-ipc", "--unshare-pid", "--unshare-net", "--unshare-uts", "--unshare-cgroup-try", "--die-with-parent", "--new-session", "--clearenv"].iter().map(|x| s(x)).collect();
    a.extend(system_args());
    a.extend([s("--proc"), s("/proc"), s("--dev"), s("/dev"), s("--tmpfs"), s("/tmp")]);
    let (bound, hidden) = folders(dir);
    for p in std::iter::once(dir.to_path_buf()).chain(bound) {
        let p = p.display().to_string();
        a.extend([s("--ro-bind"), p.clone(), p]);
    }
    for p in hidden {
        let p = p.display().to_string();
        a.extend([s("--tmpfs"), p.clone(), s("--remount-ro"), p]);
    }
    a.extend([s("--remount-ro"), s("/"), s("--chdir"), s("/")]);
    let ceiling = dir.parent().unwrap_or(dir).display().to_string();
    let env = [("PATH", "/usr/bin:/bin"), ("HOME", "/tmp"), ("LANG", "C.UTF-8"), ("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_ATTR_NOSYSTEM", "1"), ("GIT_ATTR_SOURCE", EMPTY_TREE), ("GIT_OPTIONAL_LOCKS", "0"), ("GIT_TERMINAL_PROMPT", "0"), ("GIT_NO_LAZY_FETCH", "1"), ("GIT_CEILING_DIRECTORIES", ceiling.as_str())];
    for (k, v) in env {
        a.extend([s("--setenv"), s(k), s(v)]);
    }
    a.push(s("--"));
    a.extend([prlimit.display().to_string(), format!("--cpu={CPU_SECONDS}"), s("--core=0"), s("--nofile=4096"), s("--")]);
    a.extend(git.iter().cloned());
    a
}

/// `git <sub> <args>` in `dir` inside the sandbox, its standard output piped and its error output dropped (it may quote the
/// repository). The child and everything in its namespaces die when the handle is dropped.
pub fn command(probe: &Probe, dir: &Path, sub: &str, args: &[&str]) -> Result<tokio::process::Command, Refused> {
    strict(probe).map_err(|_| Refused::NoSandbox)?;
    let prlimit = speech::prlimit().ok_or(Refused::NoSandbox)?;
    let git = gitsafe::argv(dir, &PRE, sub, args).map_err(|_| Refused::Repository)?;
    let argv = command_line(dir, &prlimit, &git);
    crate::footprint::note_spawn("git");
    let mut c = tokio::process::Command::new(&argv[0]);
    c.args(&argv[1..]).env_clear().envs(outer_env()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0).kill_on_drop(true);
    Ok(c)
}

#[cfg(test)]
#[path = "tests_gitread.rs"]
mod tests;
